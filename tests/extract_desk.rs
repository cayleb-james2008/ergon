//! Item 7: Office desk extraction — a default (non-desk) company's agent prompt
//! excludes `board`, `voice_words`, and desk-specific copy, while installing
//! `desk-suite` (via library, preset, or existing `company/desk/` data) enables them.

use ergon_rs::{
    desk, execute_tool_full, library, preset, serve, system_prompt_for_thread, Config, Person,
    ToolCtx,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn fresh_company(label: &str) -> (PathBuf, Config) {
    let root = std::env::temp_dir().join(format!("ergon-extract-desk-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config {
        memory_path: data_dir.join("memory.md"),
        data_dir,
        workspace_dir: root.join("workspace"),
        model_base_url: "http://127.0.0.1:9".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    (root, cfg)
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, serde_json::from_str(rest).unwrap_or(Value::Null))
}

fn scripted_model(tool_name: &'static str, tool_args: Value) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let p_log = prompts.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let p_log = p_log.clone();
            let tool_args = tool_args.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(st.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut buf = vec![0u8; len];
                let _ = r.read_exact(&mut buf);
                let body = String::from_utf8_lossy(&buf).into_owned();
                let req: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let sys = req["messages"][0]["content"].as_str().unwrap_or("").to_string();
                p_log.lock().unwrap().push(sys);
                let msgs = req["messages"].as_array().cloned().unwrap_or_default();
                let saw_tool_result = msgs.iter().any(|m| {
                    m["role"] == "user" && m["content"].as_str().is_some_and(|c| c.contains("Tool result"))
                });
                let reply = if saw_tool_result {
                    let last = msgs.last().and_then(|m| m["content"].as_str()).unwrap_or("");
                    json!({ "done": true, "summary": format!("Saw: {last}") })
                } else {
                    json!({ "tool": tool_name, "args": tool_args })
                };
                let payload = json!({
                    "choices": [{
                        "index": 0,
                        "message": { "role": "assistant", "content": reply.to_string() },
                        "finish_reason": "stop"
                    }]
                })
                .to_string();
                let _ = write!(
                    &st,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
            });
        }
    });
    (addr, prompts)
}

#[test]
fn non_desk_company_prompt_excludes_desk_tools_and_lines() {
    let (root, cfg) = fresh_company("non-desk");
    let lib = library::Library::load(&cfg.data_dir);
    let non_desk_prompt = system_prompt_for_thread(&cfg, &[], "t1", None);
    let non_desk_tools_bytes: usize = (0..=2).map(|s| ergon_rs::tool_registry::prompt_lines_for(s, false).len()).sum();
    let desk_tools_bytes: usize = (0..=2).map(|s| ergon_rs::tool_registry::prompt_lines_for(s, true).len()).sum();
    eprintln!("non_desk_tools_bytes={non_desk_tools_bytes} desk_tools_bytes={desk_tools_bytes}");
    eprintln!("non_desk_prompt_bytes={}", non_desk_prompt.len());

    // Neither desk-suite nor warehouse-board should be auto-installed on a fresh company.
    let person = Person { id: "alice".into(), name: "Alice".into(), role: "Member".into() };
    let starter = library::starter_suite(&person, &lib);
    assert!(!starter.installed.contains(&"desk-suite".to_string()));
    assert!(!starter.installed.contains(&"warehouse-board".to_string()));
    assert!(!desk::is_enabled(&cfg.data_dir, &[]));

    for forbidden in [
        "- board ",
        "- voice_words ",
        "warehouse board",
        "production lines A to S",
        "production-line",
        "office desk emails",
        "one price book",
        "price book",
        "quote or estimate",
    ] {
        assert!(
            !non_desk_prompt.contains(forbidden),
            "default non-desk prompt must not contain '{forbidden}' (bytes={})",
            non_desk_prompt.len()
        );
    }

    // Installing desk-suite via library item brings desk tools and copy back.
    let desk_item = lib.get("desk-suite").expect("desk-suite must exist in library catalog");
    assert_eq!(desk_item.kind, "app");
    assert!(!desk_item.auto_install);
    let desk_prompt = system_prompt_for_thread(&cfg, &[desk_item], "t1", None);
    eprintln!("desk_prompt_bytes={}", desk_prompt.len());

    assert!(desk_prompt.contains("- board ") && desk_prompt.contains("- voice_words "));
    assert!(desk_prompt.contains("office desk emails") && desk_prompt.contains("one price book"));
    assert!(
        non_desk_prompt.len() < desk_prompt.len(),
        "non-desk prompt ({}) must be measurably smaller than desk prompt ({})",
        non_desk_prompt.len(),
        desk_prompt.len()
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn desk_preset_and_install_enable_desk_without_private_demo_data() {
    let (root, cfg) = fresh_company("preset");
    let lib = Arc::new(Mutex::new(library::Library::load(&cfg.data_dir)));
    let ctx = ToolCtx {
        library: lib,
        root_data_dir: cfg.data_dir.clone(),
        person_id: "default".into(),
    };

    // voice_words is gated when desk is not enabled.
    let err = execute_tool_full(&cfg, &ctx, "voice_words", &json!({"action": "list"})).unwrap_err();
    assert!(err.contains("desk-suite"), "{err}");

    // The portable desk-suite preset carries zero private demo data.
    let p = preset::desk_suite_preset(1);
    let p_str = p.to_string();
    for private in ["Maple Grove", "Westbrook", "demo-furnishings", "RHL", "Robert H. Lord", "Dana Whitfield"] {
        assert!(!p_str.contains(private), "preset leaked private demo string: {private}");
    }
    preset::apply(&cfg.data_dir, &p).unwrap();
    assert!(desk::is_enabled(&cfg.data_dir, &[]));

    // Once preset is applied, voice_words works and prompt includes desk tools.
    let out = execute_tool_full(&cfg, &ctx, "voice_words", &json!({"action": "list"})).unwrap();
    assert!(out.contains("\"ok\":true"), "{out}");
    let prompt = system_prompt_for_thread(&cfg, &[], "t1", None);
    assert!(prompt.contains("- board ") && prompt.contains("- voice_words "));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn http_routes_and_agent_loop_gate_desk_until_installed() {
    let (root, mut cfg) = fresh_company("http");
    let (model_addr, prompts) = scripted_model("board", json!({"action": "get"}));
    cfg.model_base_url = format!("http://{model_addr}/v1");
    cfg.model_id = "stub".into();
    cfg.api_key = Some("k".into());

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve(l, c);
    });
    std::thread::sleep(Duration::from_millis(80));

    // Before installing desk-suite, /api/desk/* operational routes return 404.
    for path in ["/api/desk/directory", "/api/desk/estimates", "/api/desk/board", "/api/desk/inbox"] {
        let (st, _) = http(addr, "GET", path, &Value::Null);
        assert_eq!(st, 404, "{path} should be 404 before desk-suite is installed");
    }

    // Even if a model hallucinates calling `board`, the agent loop rejects it and prompt omits it.
    let (st, chat_before) = http(addr, "POST", "/api/chat", &json!({"message": "check board", "thread_id": "main"}));
    assert_eq!(st, 200, "{chat_before}");
    assert!(
        chat_before["summary"].as_str().unwrap_or("").contains("desk-suite"),
        "agent loop must refuse board before desk-suite install: {chat_before}"
    );
    let first_sys = prompts.lock().unwrap()[0].clone();
    assert!(!first_sys.contains("- board ") && !first_sys.contains("- voice_words "));

    // Install desk-suite through the Library API, then both routes and agent tool work.
    let (st, inst) = http(addr, "POST", "/api/suite/install", &json!({"item_id": "desk-suite"}));
    assert_eq!(st, 200, "{inst}");
    let (st, _) = http(addr, "GET", "/api/desk/directory", &Value::Null);
    assert_eq!(st, 200);
    let (st, _) = http(addr, "GET", "/api/desk/board", &Value::Null);
    assert_eq!(st, 200);

    prompts.lock().unwrap().clear();
    let (st, chat_after) = http(addr, "POST", "/api/chat", &json!({"message": "check board", "thread_id": "main"}));
    assert_eq!(st, 200, "{chat_after}");
    let second_sys = prompts.lock().unwrap()[0].clone();
    assert!(second_sys.contains("- board ") && second_sys.contains("- voice_words "));
    assert!(
        chat_after["summary"].as_str().unwrap_or("").contains("lines"),
        "board tool should succeed once desk-suite is installed: {chat_after}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
