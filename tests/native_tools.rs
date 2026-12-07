//! With `ERGON_NATIVE_TOOLS=1` the agent sends its tools as real tool definitions and reads real tool calls back:
//! several calls in one reply, the answer as plain words, a call cut off halfway asked for again, and no raw markup.
//! One test function: the setting is process-wide.

use ergon_rs::{library, run_agent_with_options, sse, AgentLoopOptions, Config, LiveRuns, Store, ToolCtx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// Runs one ask against a model that answers each request with the next of `script` (a chat-completions message),
/// and returns the reply plus every request body it saw.
fn ask(name: &str, task: &str, script: Vec<Value>) -> (String, Vec<Value>, Config) {
    let root = std::env::temp_dir().join(format!("ergon-native-tools-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
    let log = seen.clone();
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
            let n = {
                let mut l = log.lock().unwrap();
                l.push(serde_json::from_slice(&body).unwrap());
                l.len() - 1
            };
            let message = script.get(n).cloned().unwrap_or_else(|| json!({"role": "assistant", "content": "script ran out"}));
            let payload = json!({"choices": [{"message": message, "finish_reason": "stop"}]}).to_string();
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
    let out = run_agent_with_options(&cfg, &ctx, &store, &tid, task, &[], Some((&live, &bus, "default")), AgentLoopOptions { max_steps: 8, ..AgentLoopOptions::default() }).unwrap();
    let bodies = seen.lock().unwrap().clone();
    (out.summary, bodies, cfg)
}

const WORK: &str = "Read a.txt and b.txt and write no.txt";

fn call(id: &str, name: &str, args: &str) -> Value {
    json!({"id": id, "type": "function", "function": {"name": name, "arguments": args}})
}

#[test]
fn the_agent_calls_tools_natively() {
    std::env::set_var("ERGON_NATIVE_TOOLS", "1");

    // Two calls in one reply, then the answer as plain words.
    let (summary, bodies, cfg) = ask("calls", WORK, vec![
        json!({"role": "assistant", "content": "I'll look at both.", "tool_calls": [call("x1", "read_file", r#"{"path":"a.txt"}"#), call("x2", "read_file", r#"{"path":"b.txt"}"#), call("x3", "write_file", r#"{"path":"no.txt","content":"x"}"#)]}),
        json!({"role": "assistant", "content": "Both read: alpha-fact and bravo-fact agree."}),
    ]);
    assert!(summary.starts_with("Both read: alpha-fact"), "{summary}");
    assert_eq!(bodies.len(), 2, "one call for the three looks, one for the answer");
    assert!(cfg.workspace_dir.join("no.txt").exists(), "every call in the reply runs");
    let first = &bodies[0];
    assert!(first.get("response_format").is_none() && first["tool_choice"] == "auto");
    let names: Vec<&str> = first["tools"].as_array().unwrap().iter().filter_map(|t| t["function"]["name"].as_str()).collect();
    assert!(names.contains(&"read_file") && names.contains(&"emit_ui_card") && names.contains(&"query_table"), "{names:?}");
    let system = first["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("PROTOCOL: Do the work by calling the tools") && !system.contains("ONE JSON object"), "{system}");
    assert!(!system.contains("- read_file {"), "the tool lines are definitions now, not prompt text");
    let history = bodies[1]["messages"].as_array().unwrap();
    let results: Vec<_> = history.iter().filter(|m| m["role"] == "tool").collect();
    assert_eq!(results.len(), 3, "each call is followed by its own result");
    assert!(results[0]["content"].as_str().unwrap().contains("alpha-fact") && results[1]["content"].as_str().unwrap().contains("bravo-fact"));
    assert!(history.iter().any(|m| m["tool_calls"][0]["function"]["name"] == "write_file" && m["tool_calls"][0]["id"] == results[2]["tool_call_id"]));

    // A call cut off halfway is asked for again, and the retry works.
    let (summary, bodies, _) = ask("cut", WORK, vec![
        json!({"role": "assistant", "content": null, "tool_calls": [call("y1", "write_file", r#"{"path":"no.txt","content":"unfinis"#)]}),
        json!({"role": "assistant", "content": null, "tool_calls": [call("y2", "write_file", r#"{"path":"no.txt","content":"whole"}"#)]}),
        json!({"role": "assistant", "content": "Wrote no.txt."}),
    ]);
    assert!(summary.starts_with("Wrote no.txt."), "{summary}");
    assert_eq!(bodies.len(), 3);
    assert!(bodies[1]["messages"].as_array().unwrap().iter().any(|m| m["content"].as_str().is_some_and(|c| c.contains("cut off"))), "told what to do");

    // A model that writes its call as text instead (its own markup) is still read; plain words are the answer at once.
    let (summary, bodies, _) = ask("text", "What does net-30 mean?", vec![json!({"role": "assistant", "content": "The answer is 42."})]);
    assert_eq!((summary.as_str(), bodies.len()), ("The answer is 42.", 1));
    let (summary, _, cfg) = ask("markup", WORK, vec![
        json!({"role": "assistant", "content": r#"{"tool": "write_file", "args": {"path": "no.txt", "content": "x"}}"#}),
        json!({"role": "assistant", "content": "Done: no.txt is written."}),
    ]);
    assert!(summary.starts_with("Done: no.txt") && cfg.workspace_dir.join("no.txt").exists(), "{summary}");

    // Off (the default), nothing changes: the prompt carries the JSON protocol and its tool lines, and no definitions go out.
    std::env::remove_var("ERGON_NATIVE_TOOLS");
    let (_, bodies, _) = ask("off", "What does net-30 mean?", vec![json!({"role": "assistant", "content": r#"{"done": true, "summary": "Pay in 30 days."}"#})]);
    assert!(bodies[0].get("tools").is_none() && bodies[0].get("tool_choice").is_none());
    let system = bodies[0]["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("ONE JSON object") && system.contains("- read_file {\"path\"") && system.contains("Finish with done only when"), "{system}");
}
