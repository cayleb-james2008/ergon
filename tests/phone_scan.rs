//! Ergon on a phone, over the real server: one scan signs a phone in, the app can sit on the home screen, and an alert wakes a
//! phone that has Ergon closed (a local server stands in for Google's, Apple's or Mozilla's push service).

use ergon_rs::{proactive_offers, records};
use ring::signature::{UnparsedPublicKey, ECDSA_P256_SHA256_FIXED};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

struct Reply {
    status: u16,
    head: String,
    body: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
    fn cookie(&self) -> String {
        self.head
            .lines()
            .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
            .filter_map(|l| l.split_once(':').and_then(|(_, v)| v.split(';').next()).map(|c| c.trim().to_string()))
            .find(|c| c.starts_with("ergon_session="))
            .unwrap_or_default()
    }
}

fn http(port: u16, method: &str, path: &str, body: &Value, cookie: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body = body.to_string();
    let cookie = if cookie.is_empty() { String::new() } else { format!("Cookie: {cookie}\r\n") };
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\n{cookie}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let at = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..at]).to_string();
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    Reply { status, head, body: raw.get(at + 4..).unwrap_or_default().to_vec() }
}

fn start(label: &str) -> (u16, PathBuf) {
    let root = std::env::temp_dir().join(format!("ergon-phone-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = ergon_rs::Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("data/workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9/v1".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let dir = cfg.data_dir.clone();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(l, cfg, None);
    });
    std::thread::sleep(Duration::from_millis(80));
    (port, dir)
}

fn sign_up(port: u16) -> String {
    let r = http(port, "POST", "/api/auth/setup", &json!({"username": "admin", "password": "AdminPassword123"}), "");
    assert_eq!(r.status, 201);
    r.cookie()
}

#[test]
fn one_scan_signs_a_phone_in_once_and_the_app_can_sit_on_the_home_screen() {
    let (port, _) = start("scan");
    let admin = sign_up(port);
    let r = http(port, "POST", "/api/auth/users", &json!({"username": "pat", "password": "PatPassword123", "role": "member", "display_name": "Pat Lee"}), &admin);
    assert!(r.status == 200 || r.status == 201);
    let pat = http(port, "POST", "/api/auth/login", &json!({"username": "pat", "password": "PatPassword123"}), "").cookie();

    assert_eq!(http(port, "POST", "/api/auth/phone-link", &json!({}), "").status, 401, "nobody signed out can make a code");
    let link = http(port, "POST", "/api/auth/phone-link", &json!({}), &pat).json();
    let token = link["token"].as_str().expect("a one-time code").to_string();
    let minutes = (link["expires_at_ms"].as_u64().unwrap() as i64 - records::now_millis() as i64) / 60_000;
    assert!((9..=10).contains(&minutes), "the code lasts ten minutes, not {minutes}");

    let seen = http(port, "POST", "/api/auth/invite", &json!({"token": token, "peek": true}), "");
    assert_eq!(seen.json()["name"], "Pat Lee");
    let phone = http(port, "POST", "/api/auth/invite", &json!({"token": token}), "");
    assert_eq!(phone.status, 200);
    let me = http(port, "GET", "/api/auth/me", &Value::Null, &phone.cookie()).json();
    assert_eq!(me["user"]["username"], "pat", "the phone is Pat's, signed in");
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": token}), "").status, 401, "a scanned code works once");

    let again = http(port, "POST", "/api/auth/phone-link", &json!({}), &pat).json();
    let newer = http(port, "POST", "/api/auth/phone-link", &json!({}), &pat).json();
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": again["token"]}), "").status, 401, "a newer code replaces the older");
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": newer["token"]}), "").status, 200);
    assert_eq!(http(port, "POST", "/api/auth/phone-link", &json!({}), &admin).status, 200, "an administrator's own phone too");

    // Home screen: nothing here needs a sign-in, since the browser asks before anyone has signed in.
    let manifest = http(port, "GET", "/manifest.webmanifest", &Value::Null, "");
    assert_eq!((manifest.status, manifest.json()["display"].clone()), (200, json!("standalone")));
    assert!(manifest.json()["icons"].as_array().unwrap().iter().any(|i| i["sizes"] == "512x512" && i["purpose"] == "maskable"));
    let sw = http(port, "GET", "/sw.js", &Value::Null, "");
    assert!(sw.status == 200 && String::from_utf8_lossy(&sw.body).contains("addEventListener(\"push\""));
    assert!(sw.head.to_ascii_lowercase().contains("cache-control: no-cache"), "a new script must reach phones at once");
    for icon in ["/pwa/icon-192.png", "/pwa/icon-512.png", "/pwa/apple-touch-icon.png"] {
        let r = http(port, "GET", icon, &Value::Null, "");
        assert!(r.status == 200 && r.body.starts_with(b"\x89PNG"), "{icon}");
    }
}

/// A stand-in push service: answers each request with `answer(path)` and hands the request's text to the test.
fn push_service(answer: fn(&str) -> u16) -> (u16, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let text = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = text.split_whitespace().nth(1).unwrap_or("").to_string();
            let _ = s.write_all(format!("HTTP/1.1 {} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", answer(&path)).as_bytes());
            let _ = tx.send(text);
        }
    });
    (port, rx)
}

fn subscribe(dir: &Path, port: u16, paths: &[&str]) {
    let subs: Vec<Value> = paths.iter().enumerate().map(|(i, p)| json!({"id": format!("psub-{i}"), "channel": "web_push", "endpoint": format!("http://127.0.0.1:{port}{p}"), "label": "phone", "created_ms": 1})).collect();
    std::fs::write(dir.join("push_subscriptions.json"), json!({"subscriptions": subs}).to_string()).unwrap();
}

#[test]
fn an_approval_wakes_a_phone_with_ergon_closed_and_can_be_answered_from_the_alert() {
    std::env::set_var("ERGON_PUSH_TEST_SINK", "1");
    let (port, dir) = start("push");
    let admin = sign_up(port);
    let (sink, got) = push_service(|path| if path.starts_with("/gone") { 410 } else { 201 });

    let key = http(port, "GET", "/api/push/key", &Value::Null, &admin).json()["key"].as_str().unwrap().to_string();
    assert_eq!(ergon_rs::tripwire::base64_decode(&key).map(|k| (k.len(), k[0])), Some((65, 4)), "a browser-ready P-256 key");
    assert_eq!(http(port, "GET", "/api/push/key", &Value::Null, "").status, 401);
    // The key is the person's own, kept in their own folder: the same folder their alerts and subscriptions live in.
    let dir = std::fs::read_dir(dir.join("people")).unwrap().flatten().map(|e| e.path()).find(|p| p.join("vapid.pk8").exists()).expect("a key in the person's own folder");
    subscribe(&dir, sink, &["/ok/abc", "/gone/old"]);

    // An agent run asks for a yes: one decision, one notification.
    let id = records::add_decision_with(&dir, "connector_delivery", "Send the estimate to Lakeside Builders ($4,820)?", None, "t1", Value::Null);
    let secret = records::add_decision_with(&dir, "security", "Allow a new website?", None, "t1", Value::Null);
    for (title, card) in [("Approval needed", &id), ("Approval needed", &secret), ("Approval needed", &secret)] {
        proactive_offers::emit_notification(&dir, None, "default", "approval_parked", title, "parked for your person's approval", "decision", card);
    }

    // The push service is called with a signed, empty push: once for the three alerts, and once per phone.
    let mut calls = [got.recv_timeout(Duration::from_secs(10)).expect("the first phone is woken"), got.recv_timeout(Duration::from_secs(10)).expect("the second phone is woken")];
    calls.sort();
    assert!(got.recv_timeout(Duration::from_millis(3500)).is_err(), "three alerts in a burst wake each phone once");
    let ok = calls.iter().find(|c| c.starts_with("POST /ok/abc")).expect("the first phone was called");
    assert!(ok.to_ascii_lowercase().contains("content-length: 0") && ok.to_ascii_lowercase().contains("ttl: "));
    let auth = ok.lines().find_map(|l| l.strip_prefix("Authorization: vapid t=").or_else(|| l.strip_prefix("authorization: vapid t="))).expect("a vapid header");
    let (jwt, k) = auth.split_once(",k=").unwrap();
    assert_eq!(k, key, "it is signed by the key the phone subscribed with");
    let (signed, sig) = jwt.rsplit_once('.').unwrap();
    let public = ergon_rs::tripwire::base64_decode(&key).unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, &public)
        .verify(signed.as_bytes(), &ergon_rs::tripwire::base64_decode(sig).unwrap())
        .expect("the push service can check the signature");
    let claims: Value = serde_json::from_slice(&ergon_rs::tripwire::base64_decode(signed.split('.').nth(1).unwrap()).unwrap()).unwrap();
    assert_eq!(claims["aud"], format!("http://127.0.0.1:{sink}"));
    std::thread::sleep(Duration::from_millis(300));
    let left = std::fs::read_to_string(dir.join("push_subscriptions.json")).unwrap();
    assert!(left.contains("/ok/abc") && !left.contains("/gone/old"), "a phone the service says is gone is dropped: {left}");

    // The woken phone asks what is waiting: the plain question, with Yes and Not now only where that is safe.
    let alerts = http(port, "GET", "/api/push/alerts", &Value::Null, &admin).json()["alerts"].as_array().unwrap().clone();
    assert_eq!(alerts.len(), 3);
    let asked = alerts.iter().find(|a| a["decision"] == json!(id)).expect("the estimate can be answered from the alert");
    assert_eq!(asked["body"], "Send the estimate to Lakeside Builders ($4,820)?");
    assert!(alerts.iter().filter(|a| a["decision"].is_null()).count() == 2, "a security question is answered on the screen, not blind");
    assert_eq!(http(port, "GET", "/api/push/alerts", &Value::Null, "").status, 401, "nothing is shown to a signed-out phone");

    // Yes from the alert is the same answer as in the app.
    assert_eq!(http(port, "POST", &format!("/api/decisions/{id}/approve"), &json!({}), &admin).status, 200);
    let after = http(port, "GET", "/api/push/alerts", &Value::Null, &admin).json()["alerts"].as_array().unwrap().len();
    assert_eq!(after, 2, "an answered question is not shown again");
}

#[test]
fn choosing_a_named_answer_reads_as_that_answer_not_as_approved() {
    let (port, dir) = start("choice");
    let admin = sign_up(port);
    http(port, "GET", "/api/push/key", &Value::Null, &admin); // makes the person's own folder
    let dir = std::fs::read_dir(dir.join("people")).unwrap().flatten().map(|e| e.path()).find(|p| p.join("vapid.pk8").exists()).expect("the person's folder");
    let ask = records::add_decision_with(&dir, "checkpoint", "Send Harbor Dental the quote for $4,680?", None, "t1", json!({"input_mode": "choice", "choices": ["Yes, send the $4,680 quote", "No, don't send it"]}));
    // Naming nothing is refused, so a tap that picks nothing never settles the question.
    assert_eq!(http(port, "POST", &format!("/api/decisions/{ask}/approve"), &json!({}), &admin).status, 400);
    assert_eq!(http(port, "POST", &format!("/api/decisions/{ask}/approve"), &json!({"choice": "No, don't send it"}), &admin).status, 200);
    let all = http(port, "GET", "/api/decisions", &Value::Null, &admin).json();
    let said = all["decisions"].as_array().unwrap().iter().find(|d| d["id"] == ask.as_str()).unwrap()["outcome"].as_str().unwrap_or("").to_string();
    assert!(said.contains("You chose") && said.contains("No, don't send it") && !said.contains("Approved"), "{said}");
}
