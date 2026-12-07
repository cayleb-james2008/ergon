//! Several calls in one reply cost one model call, not one each, and all of them run.

use ergon_rs::{library, run_agent_with_options, sse, AgentLoopOptions, Config, LiveRuns, Store, ToolCtx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn two_files_one_model_call(name: &str, first: Value) {
    let root = std::env::temp_dir().join(format!("ergon-batched-looks-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let seen_both = Arc::new(Mutex::new(false));
    let (asked_bg, seen_bg) = (asked.clone(), seen_both.clone());
    let first = first.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut len, mut line) = (0usize, String::new());
            while reader.read_line(&mut line).is_ok() {
                let t = line.trim().to_string();
                if t.is_empty() {
                    break;
                }
                if let Some(v) = t.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
                line.clear();
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let n = asked_bg.fetch_add(1, Ordering::SeqCst);
            let all = String::from_utf8_lossy(&body).to_string();
            let reply = if n == 0 {
                first.clone()
            } else {
                *seen_bg.lock().unwrap() = all.contains("alpha-fact") && all.contains("bravo-fact");
                json!({"done": true, "summary": "Both read. a.txt and b.txt agree."})
            };
            let payload = json!({"choices": [{"message": {"role": "assistant", "content": reply.to_string()}}]}).to_string();
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            let _ = reader.into_inner().write_all(resp.as_bytes());
        }
    });
    let (data_dir, workspace_dir) = (root.join("data"), root.join("workspace"));
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir, workspace_dir, model_base_url: format!("http://127.0.0.1:{}/v1", addr.port()), model_id: "mock".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    std::fs::write(cfg.workspace_dir.join("a.txt"), "alpha-fact").unwrap();
    std::fs::write(cfg.workspace_dir.join("b.txt"), "bravo-fact").unwrap();
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&cfg.data_dir))), root_data_dir: cfg.data_dir.clone(), person_id: "default".into() };
    let store = Arc::new(Mutex::new(Store::load(&cfg.data_dir)));
    let tid = store.lock().unwrap().create_thread();
    let live: LiveRuns = Arc::new(Mutex::new(HashMap::new()));
    let bus = sse::RunEventBus::new();
    let out = run_agent_with_options(&cfg, &ctx, &store, &tid, "Read a.txt and b.txt", &[], Some((&live, &bus, "default")), AgentLoopOptions { max_steps: 6, ..AgentLoopOptions::default() }).unwrap();
    assert!(out.summary.starts_with("Both read."), "{}", out.summary);
    assert!(out.summary.contains("From: a.txt, b.txt"), "{}", out.summary);
    assert_eq!(asked.load(Ordering::SeqCst), 2, "one call for the two looks, one for the answer");
    assert!(*seen_both.lock().unwrap(), "the answer step saw both files");
    assert!(cfg.workspace_dir.join("no.txt").exists(), "every call in the reply runs, in order");
}

#[test]
fn a_reply_with_calls_reads_each_file_with_one_model_call() {
    two_files_one_model_call("calls", json!({"calls": [
        {"tool": "read_file", "args": {"path": "a.txt"}},
        {"tool": "read_file", "args": {"path": "b.txt"}},
        {"tool": "write_file", "args": {"path": "no.txt", "content": "x"}}
    ]}));
}

#[test]
fn the_parallel_call_other_models_write_works_the_same() {
    two_files_one_model_call("parallel", json!({"tool": "multi_tool_use.parallel", "args": {"tool_uses": [
        {"recipient_name": "functions.read_file", "parameters": {"path": "a.txt"}},
        {"recipient_name": "functions.read_file", "parameters": {"path": "b.txt"}},
        {"recipient_name": "functions.write_file", "parameters": {"path": "no.txt", "content": "x"}}
    ]}}));
}

#[test]
fn a_reply_with_the_path_and_content_but_no_tool_name_still_writes() {
    let root = std::env::temp_dir().join(format!("ergon-toolless-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let asked_bg = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut len, mut line) = (0usize, String::new());
            while reader.read_line(&mut line).is_ok() {
                let t = line.trim().to_string();
                if t.is_empty() { break; }
                if let Some(v) = t.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                line.clear();
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let reply = if asked_bg.fetch_add(1, Ordering::SeqCst) == 0 {
                json!({"args": {"path": "quote.md", "content": "hello"}})
            } else {
                json!({"done": true, "summary": "Saved quote.md."})
            };
            let payload = json!({"choices": [{"message": {"role": "assistant", "content": reply.to_string()}}]}).to_string();
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            let _ = reader.into_inner().write_all(resp.as_bytes());
        }
    });
    let (data_dir, workspace_dir) = (root.join("data"), root.join("workspace"));
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir, workspace_dir, model_base_url: format!("http://127.0.0.1:{}/v1", addr.port()), model_id: "mock".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&cfg.data_dir))), root_data_dir: cfg.data_dir.clone(), person_id: "default".into() };
    let store = Arc::new(Mutex::new(Store::load(&cfg.data_dir)));
    let tid = store.lock().unwrap().create_thread();
    let live: LiveRuns = Arc::new(Mutex::new(HashMap::new()));
    let bus = sse::RunEventBus::new();
    run_agent_with_options(&cfg, &ctx, &store, &tid, "Write quote.md", &[], Some((&live, &bus, "default")), AgentLoopOptions { max_steps: 6, ..AgentLoopOptions::default() }).unwrap();
    assert_eq!(std::fs::read_to_string(cfg.workspace_dir.join("quote.md")).unwrap(), "hello");
    assert_eq!(asked.load(Ordering::SeqCst), 2, "no protocol reminder round trip");
}

#[test]
fn calls_with_their_settings_beside_the_tool_name_run_too() {
    two_files_one_model_call("beside", json!({"calls": [
        {"tool": "read_file", "path": "a.txt"},
        {"tool": "read_file", "path": "b.txt"},
        {"tool": "write_file", "path": "no.txt", "content": "x"}
    ]}));
}

#[test]
fn a_second_email_card_in_one_run_replaces_the_first() {
    let root = std::env::temp_dir().join(format!("ergon-two-email-cards-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let asked_bg = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let (mut len, mut line) = (0usize, String::new());
            while reader.read_line(&mut line).is_ok() {
                let t = line.trim().to_string();
                if t.is_empty() { break; }
                if let Some(v) = t.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                line.clear();
            }
            let mut body = vec![0u8; len];
            let _ = reader.read_exact(&mut body);
            let card = |day: &str| json!({"tool": "emit_ui_card", "args": {"card": {"kind": "SummaryCard", "topic": "email", "title": "Reply", "status": "Draft", "fields": [{"label": "Day", "value": day}]}}});
            let reply = match asked_bg.fetch_add(1, Ordering::SeqCst) {
                0 => card("Tuesday"),
                1 => card("Wednesday"),
                _ => json!({"done": true, "summary": "Drafted."}),
            };
            let payload = json!({"choices": [{"message": {"role": "assistant", "content": reply.to_string()}}]}).to_string();
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            let _ = reader.into_inner().write_all(resp.as_bytes());
        }
    });
    let (data_dir, workspace_dir) = (root.join("data"), root.join("workspace"));
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir, workspace_dir, model_base_url: format!("http://127.0.0.1:{}/v1", addr.port()), model_id: "mock".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&cfg.data_dir))), root_data_dir: cfg.data_dir.clone(), person_id: "default".into() };
    let store = Arc::new(Mutex::new(Store::load(&cfg.data_dir)));
    let tid = store.lock().unwrap().create_thread();
    let live: LiveRuns = Arc::new(Mutex::new(HashMap::new()));
    let bus = sse::RunEventBus::new();
    run_agent_with_options(&cfg, &ctx, &store, &tid, "Draft a reply", &[], Some((&live, &bus, "default")), AgentLoopOptions { max_steps: 6, ..AgentLoopOptions::default() }).unwrap();
    let cards = ergon_rs::ui_cards::list_cards_for_thread(&cfg.data_dir, &tid);
    assert_eq!(cards.len(), 1, "one card for one draft");
    assert!(cards[0].card.to_json().to_string().contains("Wednesday"));
}

#[test]
fn a_summary_card_without_a_title_gets_one_from_its_topic() {
    let dir = std::env::temp_dir().join(format!("ergon-untitled-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let card = ergon_rs::ui_cards::validate_and_emit_from_args(&dir, "t1", &json!({"card": {"kind": "SummaryCard", "topic": "job", "status": "Ready", "fields": [{"label": "Line", "value": "C"}]}})).unwrap();
    assert!(card.to_json().to_string().contains("Job status"));
    assert!(ergon_rs::ui_cards::validate_and_emit_from_args(&dir, "t1", &json!({"card": {"kind": "SummaryCard", "topic": "job", "fields": []}})).is_err(), "an empty card is still an error");
}

// DeepSeek also names the batch "multi"; it was answered "unknown tool: multi" and the turn was lost.
#[test]
fn a_batch_the_model_calls_multi_runs_too() {
    two_files_one_model_call("multi", json!({"tool": "multi", "args": {"calls": [
        {"tool": "read_file", "args": {"path": "a.txt"}},
        {"tool": "read_file", "args": {"path": "b.txt"}},
        {"tool": "write_file", "args": {"path": "no.txt", "content": "x"}}
    ]}}));
}
