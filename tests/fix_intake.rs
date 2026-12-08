//! A small fix Ergon finds in itself leaves the box as one scrubbed issue for the maintainer, once, and only where a
//! repository and token were given. The only stand-in is GitHub (a local server that keeps the issues it is sent).

use ergon_rs::{improve, serve, support_tickets, Config, Person};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A tiny GitHub: lists the issues it holds, keeps each one it is sent. Returns its address and what it received.
fn github() -> (String, Arc<Mutex<Vec<Value>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", l.local_addr().unwrap());
    let held: Arc<Mutex<Vec<Value>>> = Arc::default();
    let seen = held.clone();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            // Headers and body can arrive in separate writes: read until the whole body is here.
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let want = text.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
                if n == 0 || text.split("\r\n\r\n").nth(1).is_some_and(|b| b.len() >= want) {
                    break;
                }
            }
            let req = String::from_utf8_lossy(&raw).to_string();
            let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
            let reply = if req.starts_with("POST /repos/acme/ergon/issues") {
                let mut issue: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                issue["auth"] = json!(req.lines().find(|l| l.to_lowercase().starts_with("authorization")).unwrap_or(""));
                seen.lock().unwrap().push(issue);
                "{}".to_string()
            } else if req.starts_with("GET /repos/acme/ergon/issues?labels=ergon-fix") {
                json!(seen.lock().unwrap().clone()).to_string()
            } else {
                "[]".to_string()
            };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).as_bytes());
        }
    });
    (addr, held)
}

fn small_fix(cfg: &Config, title: &str, why: &str) -> String {
    let p = improve::propose(cfg, "agent:default", "app_change", "screen:cards", title, why, &format!("Show the fields as words ({title})."), &["3 retries".to_string()]).unwrap();
    let p = improve::test(cfg, p["id"].as_str().unwrap(), &|_: &str, _: &str| Err(String::new())).unwrap();
    let person = Person { id: "default".into(), name: "Dana Whitfield".into(), role: "member".into() };
    let out = improve::settle_by_rule(cfg, &cfg.data_dir, &person, p);
    assert_eq!(out["status"], "accepted", "a small change request about Ergon is accepted by the rule: {out}");
    out["id"].as_str().unwrap().to_string()
}

#[test]
fn an_accepted_small_fix_reaches_the_maintainer_once_and_only_when_it_is_safe_to_send() {
    let root = std::env::temp_dir().join(format!("ergon-fix-intake-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let (api, held) = github();

    // Nothing is configured: the ticket stays on this box and nothing leaves.
    for k in ["ERGON_FIX_REPO", "ERGON_FIX_TOKEN", "ERGON_FIX_API"] {
        std::env::remove_var(k);
    }
    small_fix(&cfg, "Cards show raw braces", "A card for an email lists its fields as braces instead of words.");
    assert!(held.lock().unwrap().is_empty(), "no repository, no token, nothing sent");

    // Configured: the next accepted fix is filed as one labelled issue, signed in with the token, with the text as written.
    std::env::set_var("ERGON_FIX_REPO", "acme/ergon");
    std::env::set_var("ERGON_FIX_TOKEN", "t0ken");
    std::env::set_var("ERGON_FIX_API", &api);
    let id = small_fix(&cfg, "Card fields read as words", "A card for an email lists its fields as braces instead of words.");
    let sent = held.lock().unwrap().clone();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0]["labels"], json!(["ergon-fix"]));
    assert_eq!(sent[0]["title"], "Card fields read as words");
    assert!(sent[0]["body"].as_str().unwrap().contains("braces instead of words") && sent[0]["body"].as_str().unwrap().contains(&format!("ergon-fix-key:improve-{id}")));
    assert!(sent[0]["auth"].as_str().unwrap().ends_with("Bearer t0ken"), "{}", sent[0]["auth"]);

    // The same ticket never files twice, even if its card is answered again.
    let person = Person { id: "default".into(), name: "Dana Whitfield".into(), role: "member".into() };
    improve::open_ticket(&cfg, &cfg.data_dir, &person, &id);
    assert_eq!(held.lock().unwrap().len(), 1);
    assert_eq!(improve::file_fix(&format!("improve-{id}"), "x", "y", &[]), Ok(false));

    // Text that could identify a company is refused here, on the box, and the refusal is in the log.
    for text in ["Dana Whitfield asked twice", "Reported by dana@acme.example", "Quote 4411 was wrong", "Total was $68 not $680", "see https://acme.example/x"] {
        assert!(improve::file_fix("improve-x", "Bug", text, &["Dana Whitfield".into()]).is_err(), "{text}");
    }
    assert_eq!(held.lock().unwrap().len(), 1, "nothing private left the box");

    // A customer's box sends its ticket to the support hub; the hub, which holds the token, files it (once, off the request).
    std::env::set_var("ERGON_MODE", "manager");
    let hub_cfg = Config { data_dir: root.join("hub/data"), workspace_dir: root.join("hub/w"), memory_path: root.join("hub/data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    hub_cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let hub = l.local_addr().unwrap();
    std::thread::spawn(move || { let _ = serve(l, hub_cfg); });
    std::thread::sleep(std::time::Duration::from_millis(80));
    let (t, _) = support_tickets::create_ticket(&cfg.data_dir, &cfg.data_dir, "default", "Dana Whitfield", &json!({"title": "Dates read backwards on a card", "description": "A card shows the day and month the wrong way round.", "filed_by": "agent", "include_diagnostics": false, "idempotency_key": "improve-from-a-box"})).unwrap();
    let body = json!({"idempotency_key": "improve-from-a-box", "ticket": t.to_json()}).to_string();
    std::env::set_var("ERGON_SUPPORT_HUB_SECRET", "hub-secret-for-the-test");
    for i in 0..2 {
        let (ts, nonce) = (ergon_rs::records::now_millis() / 1000, format!("nonce-fix-{i}"));
        let sig = support_tickets::sign_hub_payload_with_meta("hub-secret-for-the-test", ts, &nonce, body.as_bytes());
        let mut c = TcpStream::connect(hub).unwrap();
        c.write_all(format!("POST /api/management/tickets/ingest HTTP/1.1\r\nHost: {hub}\r\nContent-Type: application/json\r\nX-Ergon-Signature: {sig}\r\nX-Ergon-Timestamp: {ts}\r\nX-Ergon-Delivery: {nonce}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        let mut raw = String::new();
        c.read_to_string(&mut raw).unwrap();
        assert!(raw.starts_with("HTTP/1.1 20"), "{raw}");
    }
    for _ in 0..40 {
        if held.lock().unwrap().len() >= 2 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));
    let sent = held.lock().unwrap().clone();
    assert_eq!(sent.len(), 2, "filed once, however many times the box sends it: {sent:?}");
    assert_eq!(sent[1]["title"], "Dates read backwards on a card");
    let _ = std::fs::remove_dir_all(&root);
}
