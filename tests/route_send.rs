//! A learned tool can post to a web app's own route: the first send waits for the yes button, nothing leaves before it.

use ergon_rs::{tools, Config};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A local server that answers every request with `reply` and keeps what it was sent.
fn stand_in(reply: String) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let mut raw = Vec::new();
            // Read the head and the whole body: a model request is bigger than one read.
            while let Ok(n) = st.read(&mut buf) {
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw);
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    body.len() >= head.lines().find_map(|h| h.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0)
                });
                if n == 0 || done {
                    break;
                }
            }
            g.lock().unwrap().push(String::from_utf8_lossy(&raw).to_string());
            let _ = write!(st, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (addr, got)
}

#[test]
fn a_web_apps_route_gets_the_row_only_after_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    let root = std::env::temp_dir().join(format!("ergon-route-{}", std::process::id()));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let (app, got) = stand_in("ok".to_string());
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let args = json!({"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": 3}, "_thread": "t1"});
    let offer = ergon_rs::records::add_decision_with(&cfg.data_dir, "tool_offer", "Would this help? New tool: x", None, "t1", json!({"tool_name": "x"}));
    let err = tools::execute_tool(&cfg, "invoke_connector", &args).unwrap_err();
    assert!(err.contains("waits for your person's yes"), "{err}");
    let _ = ergon_rs::records::resolve_decision(&cfg, &offer, false);
    let out = tools::execute_tool(&cfg, "invoke_connector", &args).unwrap();
    assert!(out.contains("parked for your person's approval"), "{out}");
    let id = out.split("decision ").nth(1).unwrap().split(')').next().unwrap().to_string();
    // the same row queued again, even with the number written as text, is the same card and the same connector
    let again = json!({"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": "3"}, "_thread": "t1"});
    let again = tools::execute_tool(&cfg, "invoke_connector", &again).unwrap();
    assert!(again.starts_with("already parked") && again.contains(&id), "one card per row: {again}");
    let text = json!({"url": format!("http://{app}/api/receive"), "payload": "{\"po\": \"PO-7\", \"qty\": 3}", "_thread": "t1"});
    let text = tools::execute_tool(&cfg, "invoke_connector", &text).unwrap();
    assert!(text.starts_with("already parked"), "the row sent as text is the same card: {text}");
    let store: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cfg.data_dir.join("connectors.json")).unwrap()).unwrap();
    assert_eq!(store["outbound"].as_array().unwrap().len(), 1, "one route, one connector");
    // a payload that is not fields (DeepSeek once sent `true`) never becomes a card
    let junk = tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/receive"), "payload": "true", "_thread": "t1"}));
    assert!(junk.as_ref().is_err_and(|e| e.contains("fields")), "{junk:?}");
    // a different address never goes out through the first one's connector
    tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/warehouse/inbound/receiving/entries/new?dock=2"), "payload": {"po": "PO-8"}, "_thread": "t1"})).unwrap();
    let held = std::fs::read_to_string(cfg.data_dir.join("decisions.json")).unwrap();
    assert!(held.contains("/entries/new?dock=2"), "held for the address asked for: {held}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(got.lock().unwrap().is_empty(), "nothing leaves before Approve");

    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "POST /api/decisions/{id}/approve HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    assert!(resp.contains(" 200 "), "{resp}");
    let sent = got.lock().unwrap().join("\n");
    assert!(sent.starts_with("POST /api/receive") && sent.contains("PO-7"), "{sent}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Their own words ("send", "log ... web app") clear other asked-for connector sends, never a route send.
#[test]
fn a_route_send_they_asked_for_in_their_own_words_still_waits_for_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-route-asked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (app, got) = stand_in("ok".to_string());
    let call = json!({"tool": "invoke_connector", "args": {"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": 3}}}).to_string();
    let (model, _) = stand_in(json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": call}, "finish_reason": "stop"}]}).to_string());
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "t".into(), api_key: Some("test-key".into()) };
    cfg.ensure_dirs().unwrap();
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let body = json!({"message": "Please log this delivery in our receiving web app and send it", "thread_id": "main"}).to_string();
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "POST /api/chat HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    assert!(got.lock().unwrap().is_empty(), "sent without Approve: {:?}", got.lock().unwrap());
    assert!(std::fs::read_to_string(cfg.data_dir.join("decisions.json")).unwrap_or_default().contains("connector_delivery"), "held as a decision: {resp}");
    let _ = std::fs::remove_dir_all(&root);
}
