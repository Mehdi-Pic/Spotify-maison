//! Pairing, and a sync started from the phone.
//!
//! The first sync that finishes after the code was typed pairs the PC and the phone: the PC sends
//! a random 32-byte token, its id and name (`POST /pair`, allowed with the code only); both keep
//! them. From then on the phone's "Sync with PC now" button asks the PC to sync, without anyone
//! at the PC:
//!
//! 1. A paired PC sends `MEDIADROP_PC <pc id>` every two seconds to UDP 47681 on the home network
//!    (the phone's discovery port). The PC does not listen on a port of its own: on a network
//!    Windows calls "Public", the firewall would drop what the phone sends it, while the answer
//!    to a packet the PC sent comes back like the discovery answer.
//! 2. A phone whose button was pressed answers with a signed request:
//!    `MEDIADROP_SYNC_REQUEST 1 <phone id> <time ms> <nonce> <port> <hmac>`, where hmac is
//!    HMAC-SHA256(token, "MEDIADROP_SYNC_REQUEST|1|<phone id>|<time>|<nonce>|<port>"). Neither the
//!    token nor the 6-digit code goes on the wire.
//! 3. The PC checks the phone id, the signature, the time (two minutes either way) and that the
//!    nonce is new, then syncs with the phone at the address the answer came from, sending
//!    `X-MediaDrop-Auth: <nonce>:<HMAC-SHA256(token, "MEDIADROP_AUTH|<nonce>")>` instead of the
//!    code. The phone accepts it for that request's nonce only.
//!
//! `android/.../sync/SyncAuth.kt` is the same code in Kotlin; the test vectors below are shared.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Plan;

pub const POLL: &str = "MEDIADROP_PC";
pub const REQUEST: &str = "MEDIADROP_SYNC_REQUEST";
pub const AUTH_HEADER: &str = "X-MediaDrop-Auth";
/// A request older (or newer) than this is refused: the clocks of the PC and the phone may differ
/// a little.
pub const MAX_AGE_MS: i64 = 120_000;
/// A sync started from the phone moves at most this many songs to the recycle bin; with more, it
/// leaves the deletions for a sync from the PC, where the list is shown first.
pub const MAX_UNATTENDED_TRASH: usize = 20;

/// What this PC keeps about the phone it is paired with (in prefs.json).
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Pairing {
    /// 32 random bytes, hex.
    pub token: String,
    pub pc_id: String,
    pub pc_name: String,
    pub phone_id: String,
    pub phone_name: String,
    /// The phone's sync address the last time ("192.168.1.20:47680").
    pub phone_addr: String,
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let pad = |b: u8| k.iter().map(|x| x ^ b).collect::<Vec<u8>>();
    let inner = Sha256::new().chain_update(pad(0x36)).chain_update(msg).finalize();
    Sha256::new().chain_update(pad(0x5c)).chain_update(inner).finalize().into()
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// `n` random bytes, hex.
pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("the system's random numbers");
    hex(&b)
}

/// Equal without telling, by its timing, how much of it matched.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn mac(token: &str, msg: &str) -> Option<String> {
    let key = unhex(token).filter(|k| k.len() == 32)?;
    Some(hex(&hmac_sha256(&key, msg.as_bytes())))
}

/// A new pairing's secrets, keeping this PC's id when it has one.
pub fn new_secrets(pc_id: Option<&str>) -> (String, String) {
    (random_hex(32), pc_id.filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| random_hex(16)))
}

/// This PC's name, as the phone shows it ("Paired with DESKTOP-1234").
pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "PC".into())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub phone_id: String,
    pub time: i64,
    pub nonce: String,
    pub port: u16,
    pub mac: String,
}

fn request_text(phone_id: &str, time: i64, nonce: &str, port: u16) -> String {
    format!("{REQUEST}|1|{phone_id}|{time}|{nonce}|{port}")
}

/// The phone's answer to a poll (here for the fake phone and the tests).
pub fn sign_request(token: &str, phone_id: &str, time: i64, nonce: &str, port: u16) -> Option<String> {
    let m = mac(token, &request_text(phone_id, time, nonce, port))?;
    Some(format!("{REQUEST} 1 {phone_id} {time} {nonce} {port} {m}"))
}

pub fn parse_request(line: &str) -> Option<Request> {
    let p: Vec<&str> = line.trim().split(' ').collect();
    if p.len() != 7 || p[0] != REQUEST || p[1] != "1" {
        return None;
    }
    let ok = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_hexdigit());
    if p[2].is_empty() || p[2].len() > 64 || !ok(p[4], 32) || !ok(p[6], 64) {
        return None;
    }
    Some(Request { phone_id: p[2].into(), time: p[3].parse().ok()?, nonce: p[4].into(), port: p[5].parse().ok()?, mac: p[6].into() })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Refused {
    OtherPhone,
    BadSignature,
    TooOld,
    Replayed,
}

/// The nonces already accepted, so the same request cannot start a second sync.
#[derive(Debug, Default)]
pub struct Replays(VecDeque<String>);

/// Checks a request against the pairing; on success remembers its nonce.
pub fn verify(req: &Request, pairing: &Pairing, now_ms: i64, seen: &mut Replays) -> Result<(), Refused> {
    if !same(&req.phone_id, &pairing.phone_id) {
        return Err(Refused::OtherPhone);
    }
    let want = mac(&pairing.token, &request_text(&req.phone_id, req.time, &req.nonce, req.port)).ok_or(Refused::BadSignature)?;
    if !same(&want, &req.mac) {
        return Err(Refused::BadSignature);
    }
    if (now_ms - req.time).abs() > MAX_AGE_MS {
        return Err(Refused::TooOld);
    }
    if seen.0.contains(&req.nonce) {
        return Err(Refused::Replayed);
    }
    seen.0.push_back(req.nonce.clone());
    if seen.0.len() > 256 {
        seen.0.pop_front();
    }
    Ok(())
}

/// The value of `X-MediaDrop-Auth` for the request with this nonce.
pub fn auth_value(token: &str, nonce: &str) -> Option<String> {
    Some(format!("{nonce}:{}", mac(token, &format!("MEDIADROP_AUTH|{nonce}"))?))
}

/// The phone's check of `X-MediaDrop-Auth` (here for the fake phone and the tests).
pub fn check_auth(value: &str, token: &str, nonce: &str) -> bool {
    !nonce.is_empty() && auth_value(token, nonce).is_some_and(|want| same(&want, value.trim()))
}

/// The plan of a sync started from the phone: with more than [`MAX_UNATTENDED_TRASH`] songs to
/// move to the recycle bin, none is moved (nor acknowledged): they wait for a sync from the PC.
pub fn unattended(mut plan: Plan) -> Plan {
    if plan.trash.len() > MAX_UNATTENDED_TRASH {
        plan.held_back = std::mem::take(&mut plan.trash);
    }
    plan
}

/// The phone's request in milliseconds since 1970 (both sides use the wall clock).
pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const NONCE: &str = "00112233445566778899aabbccddeeff";

    fn pairing() -> Pairing {
        Pairing { token: TOKEN.into(), phone_id: "phone1".into(), ..Pairing::default() }
    }

    #[test]
    fn hmac_matches_rfc_4231() {
        // Test case 2 of RFC 4231.
        assert_eq!("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843", hex(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")));
        // Test case 6: a key longer than the block.
        assert_eq!(
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
            hex(&hmac_sha256(&[0xaa; 131], b"Test Using Larger Than Block-Size Key - Hash Key First"))
        );
    }

    /// The same values are checked in SyncAuthTest.kt: both sides sign alike.
    #[test]
    fn shared_vectors_with_the_phone() {
        let line = sign_request(TOKEN, "phone1", 1_700_000_000_000, NONCE, 47680).unwrap();
        let auth = auth_value(TOKEN, NONCE).unwrap();
        assert_eq!(format!("MEDIADROP_SYNC_REQUEST 1 phone1 1700000000000 {NONCE} 47680 {REQUEST_MAC}"), line);
        assert_eq!(format!("{NONCE}:{AUTH_MAC}"), auth);
    }

    const REQUEST_MAC: &str = "0bca71283742b1d051d9f7bbba1f8d45644206a93329ce8003f0a95b51ebcfc7";
    const AUTH_MAC: &str = "7051914aae6b627e5164259d192cbfdc5a1fd3379ca08718e6af5a7828ba2db5";

    #[test]
    fn a_signed_request_is_accepted_once() {
        let now = 1_700_000_000_000;
        let line = sign_request(TOKEN, "phone1", now - 5_000, NONCE, 47680).unwrap();
        let req = parse_request(&line).unwrap();
        assert_eq!(47680, req.port);
        let mut seen = Replays::default();
        assert_eq!(Ok(()), verify(&req, &pairing(), now, &mut seen));
        assert_eq!(Err(Refused::Replayed), verify(&req, &pairing(), now, &mut seen));
    }

    #[test]
    fn forged_old_or_foreign_requests_are_refused() {
        let now = 1_700_000_000_000;
        let mut seen = Replays::default();
        let req = parse_request(&sign_request(TOKEN, "phone1", now, NONCE, 47680).unwrap()).unwrap();
        // Another port, time or phone than signed.
        for bad in [Request { port: 1234, ..req.clone() }, Request { time: now + 1, ..req.clone() }] {
            assert_eq!(Err(Refused::BadSignature), verify(&bad, &pairing(), now, &mut seen));
        }
        assert_eq!(Err(Refused::OtherPhone), verify(&Request { phone_id: "phone2".into(), ..req.clone() }, &pairing(), now, &mut seen));
        // Signed with another token.
        let other = "ff".repeat(32);
        let forged = parse_request(&sign_request(&other, "phone1", now, NONCE, 47680).unwrap()).unwrap();
        assert_eq!(Err(Refused::BadSignature), verify(&forged, &pairing(), now, &mut seen));
        // Too old, or from the future.
        let old = parse_request(&sign_request(TOKEN, "phone1", now - MAX_AGE_MS - 1, NONCE, 47680).unwrap()).unwrap();
        assert_eq!(Err(Refused::TooOld), verify(&old, &pairing(), now, &mut seen));
        let ahead = parse_request(&sign_request(TOKEN, "phone1", now + MAX_AGE_MS + 1, NONCE, 47680).unwrap()).unwrap();
        assert_eq!(Err(Refused::TooOld), verify(&ahead, &pairing(), now, &mut seen));
        // None of these used the nonce up.
        assert_eq!(Ok(()), verify(&req, &pairing(), now, &mut seen));
    }

    #[test]
    fn malformed_requests_are_not_parsed() {
        let good = sign_request(TOKEN, "phone1", 1, NONCE, 47680).unwrap();
        assert!(parse_request(&good).is_some());
        for bad in ["", "MEDIADROP_SYNC_REQUEST", &good.replace(" 1 phone1", " 2 phone1"), &good.replace(NONCE, "xyz"), &format!("{good} extra"), &good.replace("47680", "99999")] {
            assert_eq!(None, parse_request(bad), "{bad}");
        }
        // A token that is not 32 bytes signs nothing.
        assert_eq!(None, sign_request("abcd", "phone1", 1, NONCE, 47680));
    }

    #[test]
    fn the_auth_header_holds_for_its_nonce_only() {
        let v = auth_value(TOKEN, NONCE).unwrap();
        assert!(v.starts_with(NONCE));
        assert!(check_auth(&v, TOKEN, NONCE));
        assert!(!check_auth(&v, TOKEN, "ffeeddccbbaa99887766554433221100"));
        assert!(!check_auth(&v, &"ff".repeat(32), NONCE));
        assert!(!check_auth(&v, TOKEN, ""));
        assert!(!check_auth("", TOKEN, NONCE));
    }

    #[test]
    fn many_deletions_wait_for_a_sync_from_the_pc() {
        let few = Plan { trash: (0..MAX_UNATTENDED_TRASH).map(|i| format!("{i}.mp3")).collect(), ..Plan::default() };
        assert_eq!(few.clone(), unattended(few.clone()));
        let many = Plan { trash: (0..=MAX_UNATTENDED_TRASH).map(|i| format!("{i}.mp3")).collect(), ack_only: vec!["gone.mp3".into()], ..Plan::default() };
        let p = unattended(many.clone());
        assert!(p.trash.is_empty());
        assert_eq!(many.trash, p.held_back);
        assert_eq!(many.ack_only, p.ack_only);
    }

    #[test]
    fn secrets_are_random_and_keep_the_pc_id() {
        let (t1, id1) = new_secrets(None);
        let (t2, id2) = new_secrets(Some(&id1));
        assert_eq!((64, 32), (t1.len(), id1.len()));
        assert_ne!(t1, t2);
        assert_eq!(id1, id2);
    }
}
