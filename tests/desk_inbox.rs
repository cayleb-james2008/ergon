//! Proof for real incoming mail: a stand-in for Microsoft Graph serves one
//! person's inbox. New mail is routed and gets a held draft reply, nothing is
//! read twice, only GET requests reach Graph, and no mail is sent.

use ergon_rs::{plugin_cloud, secret_store, serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Hits = Arc<Mutex<Vec<(String, String)>>>;

fn decode(s: &str) -> String {
    s.replace("%20", " ").replace("%24", "$")
}

/// Graph stand-in: the inbox is a shared list, newest last.
fn fake_graph(msgs: Arc<Mutex<Vec<Value>>>) -> (SocketAddr, Hits) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let hits: Hits = Arc::default();
    let h = hits.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let (method, target) = { let mut p = line.split_whitespace(); (p.next().unwrap().to_string(), decode(p.next().unwrap())) };
            loop {
                let mut hd = String::new();
                r.read_line(&mut hd).unwrap();
                if hd == "\r\n" || hd.is_empty() { break; }
            }
            h.lock().unwrap().push((method, target.clone()));
            let all = msgs.lock().unwrap().clone();
            let value: Vec<Value> = if target.contains("$top=1&") {
                all.last().cloned().into_iter().collect()
            } else {
                let since = target.split("receivedDateTime ge ").nth(1).and_then(|s| s.split('&').next()).unwrap_or("");
                all.into_iter().filter(|m| m["receivedDateTime"].as_str().unwrap_or("") >= since).collect()
            };
            let body = json!({"value": value}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    (addr, hits)
}

/// A mail server that only counts who connects.
fn smtp_counter() -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    std::thread::spawn(move || for _ in l.incoming().flatten() { c.fetch_add(1, Ordering::SeqCst); });
    (addr, n)
}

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

fn message(id: &str, at: &str, from: &str, subject: &str, body: &str) -> Value {
    json!({"id": id, "receivedDateTime": at, "isDraft": false, "subject": subject,
        "from": {"emailAddress": {"address": from}}, "body": {"contentType": "text", "content": body}})
}

#[test]
fn new_outlook_mail_is_routed_and_drafted_but_never_sent() {
    std::env::remove_var("ERGON_MAIL_SEND");
    let root = std::env::temp_dir().join(format!("ergon-desk-inbox-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = serve(l, c); });
    std::thread::sleep(Duration::from_millis(60));

    let (smtp, smtp_hits) = smtp_counter();
    let (st, _) = call(addr, "POST", "/api/desk/demo/seed", &json!({"smtp": {"host": "127.0.0.1", "port": smtp.port(), "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"}}));
    assert_eq!(st, 201);

    // Joe has connected his Outlook (a stand-in token; the real one comes from the sign-in).
    let inbox = Arc::new(Mutex::new(vec![message("old-1", "2026-12-01T09:00:00Z", "someone@old.example", "Old mail", "Already in the inbox")]));
    let (graph, hits) = fake_graph(inbox.clone());
    let joe = cfg.person_config(&ergon_rs::Person { id: "joe-marino".into(), name: "Joe Marino".into(), role: "Account Executive".into() });
    std::fs::create_dir_all(&joe.data_dir).unwrap();
    plugin_cloud::save_oauth_app_config(&cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    secret_store::set_secret(&joe.data_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(joe.data_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "joe@demo-furnishings.example", "scopes": "Mail.Read Calendars.Read",
        "expires_at_ms": 0, "connected_at_ms": 1, "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();

    // Off until an admin turns it on: nothing is read.
    assert_eq!(call(addr, "POST", "/api/desk/inbox/check", &Value::Null).0, 400);
    assert!(hits.lock().unwrap().is_empty());

    // First check only notes where the inbox stands: old mail is not pulled in.
    assert_eq!(call(addr, "POST", "/api/desk/inbox", &json!({"enabled": true})).1["enabled"], true);
    let (st, v) = call(addr, "POST", "/api/desk/inbox/check", &Value::Null);
    assert_eq!((st, v["routed"].as_array().unwrap().len()), (200, 0));
    assert!(call(addr, "GET", "/api/desk/mail?view=audit", &Value::Null).1["mail"].as_array().unwrap().is_empty());

    // A customer's change request arrives in Joe's real inbox.
    inbox.lock().unwrap().push(message("new-1", "2026-12-06T10:00:00Z", "kdoyle@maplegrove-schools.example", "Change request: library order",
        "Hi Joe,\n\nWe need to change the chairs from 120 to 150 and add 2 more shelving units for the library. How much would that cost?\n\nThanks,\nKaren"));
    let (st, v) = call(addr, "POST", "/api/desk/inbox/check", &Value::Null);
    assert_eq!(st, 200, "{v}");
    let routed = &v["routed"][0];
    assert_eq!(routed["routing"]["owner"], "dana-whitfield", "{routed}");
    assert_eq!(routed["estimating"]["status"], "reply_held");
    assert!(routed["estimating"]["reply"]["body"].as_str().unwrap().contains("$3,213.80"));

    // Nothing is read twice.
    assert_eq!(call(addr, "POST", "/api/desk/inbox/check", &Value::Null).1["routed"].as_array().unwrap().len(), 0);
    assert_eq!(call(addr, "GET", "/api/desk/mail?view=audit", &Value::Null).1["mail"].as_array().unwrap().len(), 1);

    // Only GET reached Microsoft: nothing was changed, marked read or sent.
    assert!(hits.lock().unwrap().iter().all(|(m, p)| m == "GET" && p.starts_with("/me/mailFolders/inbox/messages")));

    // Even if Dana approves the held reply, sending is off, so no mail leaves.
    assert_eq!(call(addr, "POST", "/api/active-person", &json!({"id": "dana-whitfield"})).0, 200);
    let dec = call(addr, "GET", "/api/decisions", &Value::Null).1["decisions"].as_array().unwrap().iter()
        .find(|d| d["kind"] == "connector_delivery" && d["status"] == "pending").cloned().expect("held reply");
    let (_, done) = call(addr, "POST", &format!("/api/decisions/{}/approve", dec["id"].as_str().unwrap()), &Value::Null);
    assert!(done.to_string().contains("nothing was sent"), "{done}");
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(smtp_hits.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&root);
}
