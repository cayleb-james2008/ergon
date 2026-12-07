//! A learned tool can post to a web app's own route: the first send waits for the yes button, nothing leaves before it.

use ergon_rs::{tools, Config};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

#[test]
fn a_web_apps_route_gets_the_row_only_after_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    let root = std::env::temp_dir().join(format!("ergon-route-{}", std::process::id()));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            let mut req = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = st.read(&mut buf).unwrap_or(0);
                req.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&req).to_string();
                let want = text.split("Content-Length: ").nth(1).and_then(|r| r.split("\r\n").next()?.parse::<usize>().ok()).unwrap_or(0);
                if n == 0 || text.split("\r\n\r\n").nth(1).is_some_and(|b| b.len() >= want) { break; }
            }
            g.lock().unwrap().push(String::from_utf8_lossy(&req).to_string());
            let _ = write!(st, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
        }
    });
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let args = json!({"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": 3}, "_thread": "t1"});
    let out = tools::execute_tool(&cfg, "invoke_connector", &args).unwrap();
    assert!(out.contains("parked for your person's approval"), "{out}");
    let id = out.split("decision ").nth(1).unwrap().split(')').next().unwrap().to_string();
    // the same route twice reuses one connector
    tools::execute_tool(&cfg, "invoke_connector", &args).unwrap();
    let store: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cfg.data_dir.join("connectors.json")).unwrap()).unwrap();
    assert_eq!(store["outbound"].as_array().unwrap().len(), 1, "one route, one connector");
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
