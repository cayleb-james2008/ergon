//! A streamed answer that ends empty is asked for again instead of failing the person's task.

use ergon_rs::Config;
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn drain(stream: &TcpStream) -> String {
    let mut r = BufReader::new(stream.try_clone().unwrap());
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut b = vec![0u8; len];
    r.read_exact(&mut b).unwrap();
    String::from_utf8_lossy(&b).into_owned()
}

#[test]
fn an_empty_streamed_answer_is_asked_again() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    std::thread::spawn(move || {
        for s in model.incoming() {
            let Ok(mut s) = s else { continue };
            let body = drain(&s);
            let i = n.fetch_add(1, Ordering::SeqCst);
            let done = json!({"done": true, "summary": "Hello back."}).to_string();
            let out = if !body.contains("\"stream\":true") {
                json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": done}, "finish_reason": "stop"}]}).to_string()
            } else if i == 0 {
                "data: [DONE]\n\n".to_string() // went quiet and came back with nothing
            } else {
                format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"index": 0, "delta": {"content": done}}]}))
            };
            let kind = if out.starts_with("data:") { "text/event-stream" } else { "application/json" };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    let root = std::env::temp_dir().join(format!("ergon-stall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("workspace")).unwrap();
    std::fs::write(root.join("memory.md"), "# Memory\n").unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "hy4-flash".into(), api_key: Some("k".into()) };
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let app_port = app.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(app, cfg);
    });
    let body = json!({"message": "Say hello", "thread_id": "main"}).to_string();
    let mut c = TcpStream::connect(("127.0.0.1", app_port)).unwrap();
    write!(c, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    c.read_to_string(&mut raw).unwrap();
    assert!(raw.starts_with("HTTP/1.1 200") && raw.contains("Hello back."), "{raw}");
}
