//! Releases are built with `--no-default-features`. CI runs this file that way: a download
//! that cannot connect a computer has no computer use at all.

use ergon_rs::remote_tunnel::{connect_and_serve_node_once, enroll_or_load_identity_pinned, is_node_connected};
use ergon_rs::{serve_with_gate, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

fn post(addr: &str, path: &str, body: Value) -> (u16, Value) {
    let mut s = TcpStream::connect(addr).unwrap();
    let body = body.to_string();
    write!(s, "POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(rest).unwrap_or(Value::Null))
}

#[test]
fn a_computer_pairs_and_stays_connected_in_this_build() {
    let root = std::env::temp_dir().join(format!("ergon-release-pairing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("hub");
    let cfg = Config { workspace_dir: data.join("workspace"), memory_path: data.join("memory.md"), data_dir: data, model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "stub".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || serve_with_gate(listener, cfg, None));

    let hub = format!("http://{addr}");
    let (status, token) = post(&addr, "/api/desktop/pair-token", json!({"hub_url": hub}));
    assert_eq!(status, 201, "{token}");
    assert!(token["pairing_code"].as_str().is_some_and(|c| c.starts_with("ergonpair1.")), "{token}");
    assert_eq!(post(&addr, "/api/desktop/pair", json!({"token": "ergd_wrong", "name": "x"})).0, 401, "only a real code pairs");

    let node = root.join("node");
    let id = enroll_or_load_identity_pinned(&node, &hub, token["token"].as_str(), "PC", None).expect("pairing");
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, ident) = (stop.clone(), id.clone());
    let agent = std::thread::spawn(move || connect_and_serve_node_once(&node, &ident, true, flag, ergon_rs::desktop_driver::ActiveChildTracker::new()));
    let up = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        is_node_connected(&id.node_id)
    });
    stop.store(true, Ordering::Release);
    assert!(up, "the paired computer never connected: {:?}", agent.join());
    let _ = std::fs::remove_dir_all(&root);
}
