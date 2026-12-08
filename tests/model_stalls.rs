//! A streamed answer that ends empty is asked for again instead of failing the person's task.

use ergon_rs::Config;
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// The tests below set process-wide settings (patience, thinking), so they take turns.
static TURN: Mutex<()> = Mutex::new(());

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

/// A model that answers every streamed call with nothing for the first `empties` calls, then says hello. Every request body is kept.
fn model(empties: usize) -> (u16, Arc<Mutex<Vec<String>>>) {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let (calls, bodies) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(Vec::new())));
    let (n, seen) = (calls.clone(), bodies.clone());
    std::thread::spawn(move || {
        for s in model.incoming() {
            let Ok(mut s) = s else { continue };
            let body = drain(&s);
            seen.lock().unwrap().push(body.clone());
            let i = n.fetch_add(1, Ordering::SeqCst);
            let done = json!({"done": true, "summary": "Hello back."}).to_string();
            let out = if !body.contains("\"stream\":true") {
                json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": done}, "finish_reason": "stop"}]}).to_string()
            } else if i < empties {
                "data: [DONE]\n\n".to_string() // went quiet and came back with nothing
            } else {
                format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"index": 0, "delta": {"content": done}}]}))
            };
            let kind = if out.starts_with("data:") { "text/event-stream" } else { "application/json" };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    (port, bodies)
}

/// Asks the app "Say hello" with its model on `port`; returns the whole HTTP answer.
fn say_hello(port: u16, tag: &str) -> String {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-stall-{tag}-{}", std::process::id()));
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
    raw
}

#[test]
fn an_empty_streamed_answer_is_asked_again() {
    let (port, _) = model(1);
    let raw = say_hello(port, "once");
    assert!(raw.starts_with("HTTP/1.1 200") && raw.contains("Hello back."), "{raw}");
}

/// A service that answers nothing three times running (a busy minute) used to end the task with an error line, after
/// about twelve seconds. The task now waits it out and the person gets the answer.
#[test]
fn three_empty_answers_in_a_row_are_waited_out_not_turned_into_an_error() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("ERGON_MODEL_PATIENCE_SECS", "60");
    let (port, bodies) = model(3);
    let raw = say_hello(port, "three");
    assert!(raw.starts_with("HTTP/1.1 200") && raw.contains("Hello back."), "{raw}");
    assert!(bodies.lock().unwrap().len() >= 4);
}

/// A model that thinks hard before it answers can spend all it has on thinking and say nothing; asking again with the
/// same amount of thinking asks for the same nothing. The asking-again goes without thinking.
#[test]
fn the_asking_again_after_an_empty_answer_does_not_think() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("ERGON_REASONING_EFFORT", "auto");
    let (port, bodies) = model(1);
    let raw = say_hello(port, "think");
    assert!(raw.contains("Hello back."), "{raw}");
    let efforts: Vec<String> = bodies.lock().unwrap().iter().filter(|b| b.contains("\"stream\":true")).map(|b| serde_json::from_str::<serde_json::Value>(b).unwrap()["reasoning_effort"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(efforts, ["high", "none"], "first step thinks, the second go does not");
}

/// Waiting is for a service in a bad minute: one that keeps answering nothing ends the task, plainly, and not forever.
#[test]
fn a_service_that_never_answers_ends_the_task_with_a_plain_message() {
    let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("ERGON_MODEL_PATIENCE_SECS", "2");
    let (port, bodies) = model(usize::MAX);
    let raw = say_hello(port, "never");
    assert!(raw.starts_with("HTTP/1.1 500") && raw.contains("empty answer") && raw.contains("administrator"), "{raw}");
    assert!(bodies.lock().unwrap().len() <= 12, "it kept asking: {}", bodies.lock().unwrap().len());
}
