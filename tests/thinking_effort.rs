//! Habits of the agent loop: think only when it helps, stop fruitless searches, and never report app data no tool returned. Hy4 models (and any model with ERGON_REASONING_EFFORT=auto) think while planning and right after reading data,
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

/// Runs one chat message against a scripted model and returns every request the model got.
fn run(replies: Vec<Value>, message: &str) -> Vec<Value> {
    run_on("hy4-flash", replies, message)
}

fn run_on(model_id: &str, replies: Vec<Value>, message: &str) -> Vec<Value> {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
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
    let root = std::env::temp_dir().join(format!("ergon-think-{}-{port}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("stock.csv"), "item,qty\nblanket,4\n").unwrap();
    std::fs::write(root.join("memory.md"), "# Memory\n").unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: workspace, memory_path: root.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: model_id.into(), api_key: Some("k".into()) };
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let app_port = app.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(app, cfg);
    });
    let body = json!({"message": message, "thread_id": "main"}).to_string();
    let mut c = TcpStream::connect(("127.0.0.1", app_port)).unwrap();
    write!(c, "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    c.read_to_string(&mut raw).unwrap();
    assert!(raw.starts_with("HTTP/1.1 200"), "{raw}");
    let all = seen.lock().unwrap().clone();
    all.into_iter().filter(|b| b["messages"].to_string().contains(message)).collect()
}

#[test]
fn auto_thinks_to_plan_and_after_reading_only() {
    std::env::remove_var("ERGON_REASONING_EFFORT"); // the hy4 default
    let replies = vec![
        json!({"tool": "read_file", "args": {"path": "stock.csv"}}),
        json!({"tool": "list_dir", "args": {"path": "."}}),
        json!({"done": true, "summary": "Only 4 blankets are on hand."}),
    ];
    let efforts: Vec<String> = run(replies, "How many blankets are in stock.csv?").iter().map(|b| b["reasoning_effort"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(efforts, ["high", "high", "none"], "plan, make sense of the read, then just finish");
}

#[test]
fn a_long_fruitless_search_is_told_to_stop_and_ask() {
    let search = json!({"tool": "search_files", "args": {"query": "Okafor time log"}});
    let bodies = run(vec![search; 7], "Find my time log for Okafor");
    let told = bodies.iter().position(|b| b["messages"].to_string().contains("looked in 6 places")).expect("told to stop");
    assert_eq!(told, 6, "after the sixth search in a row, once");
}

#[test]
fn reading_on_and_on_is_told_to_answer_or_ask() {
    // Successful reads, each a little different: not a fruitless search and not a repeated call.
    // The first four come as one batched reply: each still counts as a look.
    let read = |i: u32| json!({"tool": "read_file", "args": {"path": "stock.csv", "page": i}});
    let mut replies = vec![json!({"calls": (1..=4).map(read).collect::<Vec<_>>()})];
    replies.extend((5..=9).map(read));
    let bodies = run(replies, "Sort out that stock thing");
    let told = bodies.iter().position(|b| b["messages"].to_string().contains("8 looks in a row")).expect("told to answer or ask");
    assert_eq!(told, 5, "after the eighth look in a row, once");
}

#[test]
fn an_app_answer_with_no_tool_behind_it_is_questioned_once() {
    let made_up = json!({"done": true, "summary": "Pulled last week's orders through Shopify. Top 5: mugs (41), tea (33)..."});
    let honest = json!({"done": true, "summary": "Shopify isn't connected, so I can't pull those orders yet."});
    let bodies = run(vec![made_up, honest.clone()], "Pull last week's Shopify orders and show the top 5 products");
    assert_eq!(bodies.len(), 2, "asked once more");
    assert!(bodies[1]["messages"].to_string().contains("no tool"), "told it used no tool");
    assert_eq!(run(vec![honest], "Pull this week's Shopify orders and show the top 5 products").len(), 1, "an honest 'not connected' goes straight through");
}

#[test]
fn deepseek_thinks_on_the_first_step_only_and_starts_with_the_folder_listing() {
    std::env::remove_var("ERGON_REASONING_EFFORT"); // the DeepSeek default
    let replies = vec![
        json!({"tool": "read_file", "args": {"path": "stock.csv"}}),
        json!({"tool": "read_file", "args": {"path": "stock.csv"}}),
        json!({"done": true, "summary": "Only 4 blankets are on hand."}),
    ];
    let bodies = run_on("deepseek-v4.1-flash", replies, "How many blankets are in stock.csv?");
    let efforts: Vec<&str> = bodies.iter().map(|b| b["reasoning_effort"].as_str().unwrap_or("")).collect();
    assert_eq!(efforts, ["high", "none", "none"], "plan once, then answer straight away");
    let first = bodies[0]["messages"].to_string();
    assert!(first.contains("stock.csv") && first.contains("list_dir"), "the folder look is already in the first request: {first}");
}
