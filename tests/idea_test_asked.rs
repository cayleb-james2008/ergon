//! Asked which of several ideas works, the agent must run the idea test, not work it out by hand, and
//! each idea's run must record its rows. Real server and agent loop; only the model is a script.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BACK: &str = "without running the idea test";
const WORKER_BACK: &str = "without recording this idea's rows";

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    String::from_utf8_lossy(&body).into_owned()
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let start = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    (status, raw[start..].to_string())
}

/// A model that answers by hand and stops, and only does the right thing once it is sent back.
fn serve_model() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = s2.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let body = read_request(&stream);
                seen.lock().unwrap().push(body.clone());
                let reply = if let Some(at) = body.rfind("Test this idea: ") {
                    let idea: String = body[at + 16..].chars().take(6).collect();
                    let exp_at = body.find("exp-").unwrap();
                    let exp_id: String = body[exp_at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                    if body.contains(WORKER_BACK) && !body.contains("Recorded") && !body.contains("\\\"ok\\\"") {
                        json!({"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp_id, "where": [{"col": "idea", "value": idea}], "verdict": "running"}})
                    } else {
                        json!({"done": true, "summary": "Looked at it."})
                    }
                } else {
                    json!({"done": true, "summary": "By hand, the second one does best."})
                };
                let payload = json!({"model": "stub", "choices": [{"index": 0, "message": {"role": "assistant", "content": reply.to_string()}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 1, "total_tokens": 11}})
                .to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            });
        }
    });
    (port, seen)
}

#[test]
fn an_ask_to_compare_ideas_is_sent_to_the_idea_test_and_each_idea_records_its_rows() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-idea-asked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::fs::write(data.join("workspace/weeks.csv"), "idea,signups\nnone,10\nnone,10\nIDEA-A,14\nIDEA-B,11\n").unwrap();
    let (model_port, seen) = serve_model();
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: format!("http://127.0.0.1:{model_port}/v1"),
        model_id: "stub".into(),
        api_key: Some("test-key".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    let ask = |message: &str, thread: &str| -> Vec<String> {
        seen.lock().unwrap().clear();
        let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": message, "thread_id": thread}).to_string()));
        assert_eq!(st, 200, "{b}");
        seen.lock().unwrap().clone()
    };

    let calls = ask("Compare these promos and tell me which one works: free delivery or ten percent off", "main");
    assert!(calls[0].contains("IDEA TEST:"), "the run is told up front");
    assert_eq!(calls.len(), 2, "sent back once, then left to finish");
    assert!(calls[1].contains(BACK));

    let calls = ask("Compare the two supplier quotes we got and say which is cheaper", "main");
    assert!(calls.iter().all(|c| !c.contains(BACK) && !c.contains("IDEA TEST:")), "comparing things that are not ideas is left alone");

    let body = json!({"goal": "more signups", "metric_name": "signups", "budget_usd": 1.0, "ideas": ["IDEA-A referral", "IDEA-B form"],
        "measure": {"path": "weeks.csv", "fn": "avg", "col": "signups"}, "baseline_where": [{"col": "idea", "value": "none"}]});
    let (st, b) = http(app, "POST", "/api/growth/experiments/run", Some(&body.to_string()));
    assert_eq!(st, 202, "{b}");
    let after: Vec<Value> = (0..600)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            let (_, b) = http(app, "GET", "/api/decisions", None);
            let cards = serde_json::from_str::<Value>(&b).ok()?["decisions"].as_array()?.clone();
            cards.iter().any(|c| c["kind"].as_str().is_some_and(|k| k.starts_with("growth"))).then(|| {
                let all: Value = serde_json::from_str(&std::fs::read_to_string(data.join("company/growth_experiments.json")).unwrap()).unwrap();
                all["experiments"].as_array().unwrap().iter().map(|e| e["metric_after"].clone()).collect()
            })
        })
        .expect("the batch posts its card");
    assert_eq!(after.iter().filter(|v| v.is_number()).count(), 2, "both runs recorded after being sent back: {after:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn idea_tool_settings_with_no_action_are_refused_not_answered_with_a_list() {
    let data = std::env::temp_dir().join(format!("ergon-idea-noaction-{}", std::process::id()));
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    let cfg = Config { data_dir: data.clone(), workspace_dir: data.join("workspace"), memory_path: data.join("memory.md"), model_base_url: String::new(), model_id: "stub".into(), api_key: None };
    let ctx = ergon_rs::ToolCtx { library: Arc::new(Mutex::new(ergon_rs::library::Library::load(&data))), root_data_dir: data.clone(), person_id: "you".into() };
    let call = |args: Value| ergon_rs::execute_tool_full(&cfg, &ctx, "growth_loop", &args);
    assert!(call(json!({"goal": "bigger orders"})).unwrap_err().contains("run_experiments"));
    assert!(call(json!({"action": "compare"})).unwrap_err().contains("run_experiments"));
    assert!(call(json!({"_thread": "main"})).is_ok(), "a bare call still lists");
    let _ = std::fs::remove_dir_all(&data);
}
