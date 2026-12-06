//! Two-step sign-in with an authenticator app (RFC 6238 codes: 6 digits, 30 seconds, SHA-1, the
//! setup every authenticator app understands). A person turns it on from their own account; once
//! on, a password alone no longer signs them in. An administrator can switch it off for someone
//! who lost their phone. Secrets live in `auth_two_step.json` (0600), next to the password hashes.

use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
const STEP_MS: u64 = 30_000;
const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

fn hmac_sha1(key: &[u8], msg: &[u8]) -> Vec<u8> {
    ring::hmac::sign(&ring::hmac::Key::new(ring::hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, key), msg).as_ref().to_vec()
}

pub fn base32(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0);
    for b in data {
        buf = (buf << 8) | *b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(B32[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        out.push(B32[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

pub fn unbase32(text: &str) -> Option<Vec<u8>> {
    let (mut buf, mut bits, mut out) = (0u32, 0, Vec::new());
    for c in text.bytes().filter(|c| *c != b' ') {
        buf = (buf << 5) | B32.iter().position(|x| *x == c.to_ascii_uppercase())? as u32;
        bits += 5;
        if bits >= 8 {
            out.push((buf >> (bits - 8)) as u8);
            bits -= 8;
        }
    }
    Some(out)
}

/// The six-digit code for a secret at a time step.
pub fn code_at(secret: &[u8], step: u64) -> String {
    let h = hmac_sha1(secret, &step.to_be_bytes());
    let o = (h[19] & 0xf) as usize;
    let n = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]) % 1_000_000;
    format!("{n:06}")
}

fn path(root: &Path) -> PathBuf {
    root.join("auth_two_step.json")
}

fn read(root: &Path) -> Value {
    std::fs::read_to_string(path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn edit<T>(root: &Path, f: impl FnOnce(&mut Value) -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = read(root);
    let out = f(&mut v);
    if let Ok(b) = serde_json::to_vec_pretty(&v) {
        let _ = atomic_write_bytes_with_mode(&path(root), &b, Some(0o600));
    }
    out
}

pub fn enabled(root: &Path, user_id: &str) -> bool {
    read(root)[user_id]["enabled"] == true
}

/// Starts setup: a fresh secret that does nothing until a first correct code confirms it.
pub fn begin(root: &Path, user_id: &str, account: &str) -> Result<Value, String> {
    if enabled(root, user_id) {
        return Err("two-step sign-in is already on".into());
    }
    let mut raw = [0u8; 20];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut raw).map_err(|_| "no randomness available".to_string())?;
    let secret = base32(&raw);
    edit(root, |v| v[user_id] = json!({"secret": secret, "enabled": false, "last_step": 0}));
    let label = account.replace([':', '?', '&', '#', ' '], "_");
    Ok(json!({"secret": secret, "otpauth": format!("otpauth://totp/Ergon:{label}?secret={secret}&issuer=Ergon&algorithm=SHA1&digits=6&period=30")}))
}

/// Checks a code (this step or one either side, for clock drift). A code works once.
fn accept(root: &Path, user_id: &str, code: &str, now: u64) -> bool {
    let code = code.trim().replace(' ', "");
    edit(root, |v| {
        let Some(secret) = v[user_id]["secret"].as_str().and_then(unbase32) else { return false };
        let last = v[user_id]["last_step"].as_u64().unwrap_or(0);
        let here = now / STEP_MS;
        let Some(step) = (here.saturating_sub(1)..=here + 1).find(|s| *s > last && code_at(&secret, *s) == code) else { return false };
        v[user_id]["last_step"] = json!(step);
        true
    })
}

/// First correct code turns it on.
pub fn confirm(root: &Path, user_id: &str, code: &str) -> Result<(), String> {
    if enabled(root, user_id) || read(root)[user_id]["secret"].is_null() {
        return Err("start setup first".into());
    }
    if !accept(root, user_id, code, now_millis()) {
        return Err("that code is not right; check the clock on your phone and try the next one".into());
    }
    edit(root, |v| v[user_id]["enabled"] = json!(true));
    Ok(())
}

/// At sign-in: Ok when the person has no second step, or gave a good code.
pub fn check_login(root: &Path, user_id: &str, code: &str) -> Result<(), String> {
    if !enabled(root, user_id) {
        return Ok(());
    }
    if code.trim().is_empty() {
        return Err("two-step code required".into());
    }
    if accept(root, user_id, code, now_millis()) { Ok(()) } else { Err("that two-step code is not right".into()) }
}

/// Switching off needs a current code from the person, or an administrator (`code` ignored).
pub fn disable(root: &Path, user_id: &str, code: Option<&str>) -> Result<(), String> {
    if let Some(c) = code {
        if enabled(root, user_id) && !accept(root, user_id, c, now_millis()) {
            return Err("that two-step code is not right".into());
        }
    }
    edit(root, |v| {
        v.as_object_mut().map(|o| o.remove(user_id));
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_published_rfc_vectors() {
        assert_eq!(hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")), "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");
        // RFC 6238 appendix B, SHA-1 secret "12345678901234567890", time 59 s: 94287082, so six digits are 287082.
        assert_eq!(code_at(b"12345678901234567890", 59 / 30), "287082");
        assert_eq!(code_at(b"12345678901234567890", 1_111_111_109 / 30), "081804");
        assert_eq!(unbase32(&base32(b"12345678901234567890")).unwrap(), b"12345678901234567890");
    }

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }
}
