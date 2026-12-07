//! `ERGON_JSON_MODE`: "chat" asks for strict JSON on the chat agent's steps only, "1" on every call, unset on none.
//! Its own test binary: the setting is process-wide.

use ergon_rs::{call_model, llm, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Makes one plain call and one chat-agent step against a scripted model; returns whether each asked for strict JSON.
fn asks_for_json(setting: Option<&str>) -> (bool, bool) {
    match setting {
        Some(v) => std::env::set_var("ERGON_JSON_MODE", v),
        None => std::env::remove_var("ERGON_JSON_MODE"),
    }
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for s in model.incoming().flatten() {
            let mut r = BufReader::new(s.try_clone().unwrap());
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
            log.lock().unwrap().push(serde_json::from_slice(&b).unwrap());
            let reply = json!({"done": true, "summary": "ok"}).to_string();
            let out = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let mut s = s;
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
        }
    });
    let root = std::env::temp_dir().join(format!("ergon-json-mode-{}-{port}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "deepseek-v4.1-flash".into(), api_key: Some("k".into()) };
    let msgs = [json!({"role": "user", "content": "hi"})];
    call_model(&cfg, "plain", &msgs).unwrap();
    llm::agent_step(&cfg, "agent", &msgs, None, None).unwrap();
    let bodies = seen.lock().unwrap().clone();
    assert_eq!(bodies.len(), 2);
    (bodies[0].get("response_format").is_some(), bodies[1].get("response_format").is_some())
}

#[test]
fn json_mode_reaches_the_chat_agent_only_when_asked_to() {
    assert_eq!(asks_for_json(None), (false, false), "off by default");
    assert_eq!(asks_for_json(Some("chat")), (false, true), "chat agent steps only");
    assert_eq!(asks_for_json(Some("1")), (true, true), "every call");
    assert_eq!(asks_for_json(Some("chat")), (false, true), "the agent mark does not stay on after its step");
}
