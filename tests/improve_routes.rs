//! The proposal queue over HTTP: anyone can file, an administrator decides, a change request about
//! Ergon itself becomes a support ticket, the pause switch stops everything, and the log stays intact.

use ergon_rs::{improve, serve, support_tickets, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap_or(Value::Null))
}

#[test]
fn a_change_request_is_filed_decided_ticketed_and_logged_and_the_pause_switch_stops_it() {
    std::env::set_var("ERGON_MODE", "manager");
    let root = std::env::temp_dir().join(format!("ergon-improve-routes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = serve(l, c); });
    std::thread::sleep(Duration::from_millis(60));

    // Someone's agent notices a confusing screen and files a change request.
    let (st, p) = call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "screen:invoices", "title": "The Send button is hard to find on the invoice screen", "why": "Four people asked where to send an invoice", "after": "Move Send next to Save. ".repeat(80), "evidence": ["4 retries", "2 support requests"]}));
    assert_eq!(st, 200, "{p}");
    assert_eq!(p["status"], "ready", "nothing to replay, so it goes straight to a person: {p}");
    let id = p["id"].as_str().unwrap().to_string();

    // Protected areas and secrets are refused on arrival.
    assert_eq!(call(addr, "POST", "/api/improve/proposals", &json!({"kind": "setting", "target": "approval rules", "title": "x", "why": "y", "after": "never ask"})).0, 400);
    assert_eq!(call(addr, "POST", "/api/improve/proposals", &json!({"kind": "prompt", "target": "prompt:x", "title": "x", "why": "y", "after": "use key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"})).0, 400);

    // A signal is recorded under the caller, not whoever the body claims.
    assert_eq!(call(addr, "POST", "/api/improve/signal", &json!({"kind": "retry", "target": "screen:invoices", "person_id": "someone-else", "note": "asked twice"})).0, 200);
    assert_eq!(improve::signals(&cfg).last().unwrap()["person_id"], "default");

    let (st, view) = call(addr, "GET", "/api/improve", &Value::Null);
    assert_eq!(st, 200);
    assert_eq!(view["proposals"][0]["id"], id.as_str());

    // Approving a change request opens one ticket for the team and switches nothing on.
    let (st, done) = call(addr, "POST", &format!("/api/improve/{id}/approve"), &Value::Null);
    assert_eq!((st, done["status"].as_str()), (200, Some("accepted")), "{done}");
    call(addr, "POST", &format!("/api/improve/{id}/approve"), &Value::Null);
    let tickets = support_tickets::list_tickets(&cfg.data_dir, "default", true);
    assert_eq!(tickets.len(), 1, "once, however many times it is approved");
    assert!(improve::active_value(&cfg, "screen:invoices").is_none());

    // Pause stops new proposals; resume brings them back.
    assert_eq!(call(addr, "POST", "/api/improve/pause", &json!({"on": true})).1["paused"], true);
    assert_eq!(call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "screen:x", "title": "t", "why": "w", "after": "a"})).0, 400);
    call(addr, "POST", "/api/improve/pause", &json!({"on": false}));

    // The weekly page and the log tell the same story, and the log is intact.
    let (_, report) = call(addr, "GET", "/api/improve/report", &Value::Null);
    assert!(report.to_string().contains("The Send button"), "{report}");
    assert!(improve::verify_audit(&cfg));
    let events: Vec<String> = improve::audit_entries(&cfg).iter().map(|e| e["event"].as_str().unwrap_or("").to_string()).collect();
    assert!(events.contains(&"accepted".to_string()) && events.contains(&"paused".to_string()), "{events:?}");
    let _ = std::fs::remove_dir_all(&root);
}
