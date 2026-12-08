//! What goes wrong with the model itself is counted, so the weekly report can say it: a reply Ergon could not read
//! and had to ask for again, and a call that failed outright. Box Health reads the same counts.

use ergon_rs::{improve, Config};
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

/// A model that answers its first call with `first` (an HTTP status and body) and every later call with a plain "done".
fn chat_with_model(tag: &str, first: (u16, String)) -> (Config, String) {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for s in model.incoming() {
            let Ok(mut s) = s else { continue };
            let body = drain(&s);
            let (status, out) = if calls.fetch_add(1, Ordering::SeqCst) == 0 { first.clone() } else { (200, json!({"done": true, "summary": "Hello back."}).to_string()) };
            let stream = body.contains("\"stream\":true");
            let payload = match (status, stream) {
                (200, true) => format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"index": 0, "delta": {"content": out}}]})),
                (200, false) => json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": out}, "finish_reason": "stop"}]}).to_string(),
                _ => out,
            };
            let kind = if status == 200 && stream { "text/event-stream" } else { "application/json" };
            let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    let root = std::env::temp_dir().join(format!("ergon-model-signals-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("workspace")).unwrap();
    std::fs::write(root.join("memory.md"), "# Memory\n").unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "hy4-flash".into(), api_key: Some("k".into()) };
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let app_port = app.local_addr().unwrap().port();
    let served = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(app, served);
    });
    let body = json!({"message": "Say hello", "thread_id": "main"}).to_string();
    let mut c = TcpStream::connect(("127.0.0.1", app_port)).unwrap();
    write!(c, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    c.read_to_string(&mut raw).unwrap();
    (cfg, raw)
}

fn counted(cfg: &Config, kind: &str) -> usize {
    improve::signals(cfg).iter().filter(|s| s["kind"] == kind && s["target"] == "model:hy4-flash").count()
}

#[test]
fn a_reply_that_had_to_be_asked_for_again_is_counted() {
    let unreadable = "<｜DSML｜function_calls><｜DSML｜invoke name=".to_string();
    let (cfg, raw) = chat_with_model("garbled", (200, unreadable));
    assert!(raw.contains("Hello back."), "{raw}");
    assert_eq!(counted(&cfg, "garbled"), 1);
    assert_eq!(counted(&cfg, "error"), 0);
    let day = ergon_rs::model_gate::replies_last_day(); // Box Health reads these
    assert!(day[0] >= 1 && day[1] >= 1, "one reply read fine and one asked again: {day:?}");
    let report = improve::weekly_report(&cfg, ergon_rs::records::now_millis());
    assert!(report["text"].as_str().unwrap().contains("Along the way: 1 AI answer had to be asked for again."), "{report}");
}

#[test]
fn a_failed_model_call_is_counted() {
    let (cfg, _) = chat_with_model("failed", (401, json!({"error": {"message": "bad key"}}).to_string()));
    assert_eq!(counted(&cfg, "error"), 1);
    assert!(ergon_rs::model_gate::replies_last_day()[2] >= 1, "the failed call reaches Box Health");
}
