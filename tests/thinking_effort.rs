//! Hy4 models (and any model with ERGON_REASONING_EFFORT=auto) think while planning and right after reading data,
//! and answers straight away otherwise. Its own test binary: the setting is process-wide.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

fn body_of(stream: &TcpStream) -> String {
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
fn auto_thinks_to_plan_and_after_reading_only() {
    std::env::remove_var("ERGON_REASONING_EFFORT"); // the hy4 default
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let replies = [
        json!({"tool": "read_file", "args": {"path": "stock.csv"}}),
        json!({"tool": "list_dir", "args": {"path": "."}}),
        json!({"done": true, "summary": "Only 4 blankets are on hand."}),
    ];
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for (i, s) in model.incoming().enumerate() {
            let Ok(mut s) = s else { continue };
            log.lock().unwrap().push(serde_json::from_str(&body_of(&s)).unwrap());
            let reply = replies.get(i).cloned().unwrap_or(json!({"done": true, "summary": "done"})).to_string();
            let out = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    let root = std::env::temp_dir().join(format!("ergon-think-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("stock.csv"), "item,qty\nblanket,4\n").unwrap();
    std::fs::write(root.join("memory.md"), "# Memory\n").unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: workspace, memory_path: root.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "hy4-flash".into(), api_key: Some("k".into()) };
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let app_port = app.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(app, cfg);
    });
    let body = json!({"message": "How many blankets are in stock.csv?", "thread_id": "main"}).to_string();
    let mut c = TcpStream::connect(("127.0.0.1", app_port)).unwrap();
    write!(c, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    c.read_to_string(&mut raw).unwrap();
    assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
    let efforts: Vec<String> = seen.lock().unwrap().iter().filter(|b| b["messages"].to_string().contains("blankets are in stock")).map(|b| b["reasoning_effort"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(efforts, ["high", "high", "none"], "plan, make sense of the read, then just finish");
}
