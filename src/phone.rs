//! Ergon on a phone: the files that let it sit on the home screen, and alerts that reach the phone with Ergon closed.
//!
//! The alert is a Web Push with nothing in it: Ergon (signed in as the person) says what is waiting once the phone wakes, so
//! neither Google, Apple nor Mozilla, who carry the push, ever see a word of it. Each person has their own signing key (VAPID,
//! RFC 8292), kept in their own data folder.

use crate::proactive_offers::{list_push_subscriptions, load_notifications, push_subscriptions_path, remove_push_subscription};
use crate::records::{load_decisions, now_millis};
use ring::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

const MANIFEST: &str = r##"{"name":"Ergon","short_name":"Ergon","start_url":"/","scope":"/","display":"standalone","background_color":"#13151a","theme_color":"#13151a","icons":[{"src":"/pwa/icon-192.png","sizes":"192x192","type":"image/png"},{"src":"/pwa/icon-512.png","sizes":"512x512","type":"image/png"},{"src":"/pwa/icon-512.png","sizes":"512x512","type":"image/png","purpose":"maskable"}]}"##;

/// The home-screen files, by URL path: content type and bytes.
pub fn asset(path: &str) -> Option<(&'static str, &'static [u8])> {
    Some(match path {
        "/manifest.webmanifest" => ("application/manifest+json", MANIFEST.as_bytes()),
        "/sw.js" => ("text/javascript; charset=utf-8", include_bytes!("pwa/sw.js")),
        "/pwa/icon-192.png" => ("image/png", include_bytes!("pwa/icon-192.png")),
        "/pwa/icon-512.png" => ("image/png", include_bytes!("pwa/icon-512.png")),
        "/pwa/apple-touch-icon.png" => ("image/png", include_bytes!("pwa/apple-touch-icon.png")),
        _ => return None,
    })
}

fn key_pair(dir: &Path) -> Result<EcdsaKeyPair, String> {
    static MAKING: Mutex<()> = Mutex::new(());
    let _one_at_a_time = MAKING.lock().unwrap_or_else(|p| p.into_inner());
    let file = dir.join("vapid.pk8");
    let rng = ring::rand::SystemRandom::new();
    let pkcs8 = match std::fs::read(&file) {
        Ok(b) => b,
        Err(_) => {
            let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).map_err(|_| "could not make this person's push key".to_string())?;
            crate::tools::atomic_write_bytes_with_mode(&file, doc.as_ref(), Some(0o600)).map_err(|e| e.to_string())?;
            doc.as_ref().to_vec()
        }
    };
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng).map_err(|_| "this person's push key is damaged".to_string())
}

/// What the phone's browser needs to subscribe to this person's alerts (the key as the browser wants it).
pub fn public_key(dir: &Path) -> Result<String, String> {
    Ok(b64(key_pair(dir)?.public_key().as_ref()))
}

fn b64(bytes: &[u8]) -> String {
    crate::auth::base64url_encode_nopad(bytes)
}

/// The `Authorization` header that proves to the push service which server is asking (RFC 8292).
fn vapid_header(kp: &EcdsaKeyPair, endpoint: &str) -> Result<String, String> {
    let origin: String = endpoint.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    let sub = std::env::var("ERGON_PUBLIC_URL").ok().filter(|u| u.starts_with("https://")).unwrap_or_else(|| "mailto:ergon@localhost".to_string());
    let claims = json!({"aud": origin, "exp": now_millis() / 1000 + 12 * 3600, "sub": sub});
    let body = format!("{}.{}", b64(br#"{"typ":"JWT","alg":"ES256"}"#), b64(claims.to_string().as_bytes()));
    let sig = kp.sign(&ring::rand::SystemRandom::new(), body.as_bytes()).map_err(|_| "could not sign the push".to_string())?;
    Ok(format!("vapid t={body}.{},k={}", b64(sig.as_ref()), b64(kp.public_key().as_ref())))
}

/// One empty push. `Err(code)` is the push service's answer (0: could not reach it); 404 and 410 mean the phone has gone.
fn send(endpoint: &str, kp: &EcdsaKeyPair) -> Result<(), u16> {
    let auth = vapid_header(kp, endpoint).map_err(|_| 0u16)?;
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(10)).redirects(0).build();
    match agent.post(endpoint).set("Authorization", &auth).set("TTL", "14400").set("Urgency", "high").send_bytes(&[]) {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code, _)) => Err(code),
        Err(_) => Err(0),
    }
}

/// Wakes every phone this person has set up. Pushes in a burst share one wake-up, sent a moment after the first.
pub fn push_soon(dir: &Path) {
    static WAITING: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    let mut waiting = WAITING.lock().unwrap_or_else(|p| p.into_inner());
    if !push_subscriptions_path(dir).exists() || !waiting.get_or_insert_with(HashSet::new).insert(dir.to_path_buf()) {
        return;
    }
    let dir = dir.to_path_buf();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        WAITING.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashSet::new).remove(&dir);
        wake_all(&dir);
    });
}

fn wake_all(dir: &Path) {
    let Ok(kp) = key_pair(dir) else { return };
    // Tests point a phone at a local sink; otherwise only a push service's own public https address is called.
    let sink = std::env::var_os("ERGON_PUSH_TEST_SINK").is_some();
    for s in list_push_subscriptions(dir).into_iter().filter(|s| s.channel == "web_push" && s.endpoint != "browser://local") {
        if !sink && (!s.endpoint.starts_with("https://") || crate::tripwire::check_egress_for(dir, &s.endpoint, "push").is_err()) {
            continue;
        }
        match send(&s.endpoint, &kp) {
            Err(404 | 410) => drop(remove_push_subscription(dir, &s.id)),
            Err(code) if code != 0 => crate::logging::warn("ergon::phone", &format!("a phone's push service answered {code}")),
            _ => {}
        }
    }
}

/// Decisions a person may answer straight from the lock screen: a plain yes or no, where the question says it all.
/// A question the agent asked in its own words ("checkpoint") counts too, but only when the alert shows all of it.
const ANSWERABLE: &[&str] = &["question", "checkpoint", "tool_offer", "connector_delivery", "plugin_action", "cli_adapter", "mcp_tool_call", "pc_work", "memory_note", "repeat_task", "install_app"];
/// How much of a question the alert shows. A Yes is only offered on what the person can read in full.
const SHOWN: usize = 240;

fn clip(s: &str) -> String {
    if s.chars().count() <= SHOWN { s.to_string() } else { format!("{}…", s.chars().take(SHOWN - 1).collect::<String>().trim_end()) }
}

/// What a woken phone shows: the last few things that need this person and are still unread, newest first.
pub fn alerts(dir: &Path) -> Vec<Value> {
    let (now, pending) = (now_millis(), load_decisions(dir));
    load_notifications(dir)
        .into_iter()
        .rev()
        .filter(|n| !n.read && now.saturating_sub(n.ts_ms) < 15 * 60_000)
        // A question that has been answered since needs no alert.
        .filter(|n| n.card_type != "decision" || n.card_id.is_empty() || pending.iter().any(|d| d["status"] == "pending" && d["id"] == n.card_id.as_str()))
        .take(3)
        .map(|n| {
            let d = pending.iter().find(|d| d["status"] == "pending" && n.card_type == "decision" && d["id"] == n.card_id.as_str());
            let body = d.and_then(|d| d["summary"].as_str()).filter(|s| !s.is_empty()).map(str::to_string).unwrap_or(n.body);
            let plain = |d: &Value| matches!(d["input_mode"].as_str(), None | Some("approve_reject")) && d["inspect_files"].as_array().is_none_or(|f| f.is_empty());
            let simple = d.filter(|d| plain(d) && d["kind"].as_str().is_some_and(|k| ANSWERABLE.contains(&k)) && body.chars().count() <= SHOWN);
            json!({"id": n.id, "title": n.title, "body": clip(&body), "decision": simple.map(|d| d["id"].clone())})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};

    #[test]
    fn the_push_proves_who_sent_it_and_only_to_the_service_it_is_for() {
        let dir = std::env::temp_dir().join(format!("ergon-phone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (kp, public) = (key_pair(&dir).unwrap(), public_key(&dir).unwrap());
        assert_eq!(public, b64(key_pair(&dir).unwrap().public_key().as_ref()), "the key is kept, not remade");
        let header = vapid_header(&kp, "https://fcm.googleapis.com/fcm/send/abc").unwrap();
        let rest = header.strip_prefix("vapid t=").unwrap();
        let (jwt, k) = rest.split_once(",k=").unwrap();
        assert_eq!(k, public);
        let (signed, sig) = jwt.rsplit_once('.').unwrap();
        let sig = crate::tripwire::base64_decode(sig).unwrap();
        UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, kp.public_key().as_ref()).verify(signed.as_bytes(), &sig).expect("signature checks out");
        let claims: Value = serde_json::from_slice(&crate::tripwire::base64_decode(signed.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_yes_is_only_offered_on_a_question_the_alert_shows_in_full() {
        let alert = |n: usize, prompt: &str, extra: Value| {
            let dir = std::env::temp_dir().join(format!("ergon-phone-alerts-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let id = crate::records::add_decision_with(&dir, "checkpoint", prompt, None, "t", extra);
            crate::proactive_offers::emit_notification(&dir, None, "pat", "approval_parked", "Checkpoint awaiting your input", prompt, "decision", &id);
            let got = alerts(&dir).remove(0);
            let _ = std::fs::remove_dir_all(&dir);
            (got, id)
        };
        let (a, id) = alert(1, "Send Harbor Dental the quote for $4,680?", json!({"input_mode": "approve_reject"}));
        assert_eq!(a["decision"], id.as_str(), "a short yes-or-no the agent asked can be answered from the alert");
        let long = "Is this right? ".repeat(30);
        let (a, _) = alert(2, &long, json!({"input_mode": "approve_reject"}));
        assert!(a["decision"].is_null() && a["body"].as_str().unwrap().chars().count() <= SHOWN, "a question too long to show in full opens Ergon");
        let (a, _) = alert(3, "Which day?", json!({"input_mode": "choice", "choices": ["Tue", "Wed"]}));
        assert!(a["decision"].is_null(), "a question with named choices opens Ergon");
        let (a, _) = alert(4, "Is the draft fine?", json!({"input_mode": "approve_reject", "inspect_files": ["draft.md"]}));
        assert!(a["decision"].is_null(), "files to look at open Ergon");
    }
}
