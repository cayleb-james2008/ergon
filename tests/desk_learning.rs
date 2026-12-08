//! A desk learns its person: corrections in chat, edits to what the agent made, and a card turned down
//! with a reason become standing preferences in that person's memory. Real server and routes; only the
//! model is a stand-in that answers the reading step by the person's words and every other call with "done".

use ergon_rs::{desk_learning, records, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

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

/// What the reading step answers for each thing a person says.
fn read_moment(person: &str) -> Value {
    let p = person.to_lowercase();
    if p.contains("cents") {
        json!({"correction": true, "rules": ["Write money in whole dollars with a $ sign and no cents."], "replaces": []})
    } else if p.contains("cc pat") {
        json!({"correction": true, "rules": ["Copy pat@company.example on every quote."], "replaces": []})
    } else if p.contains("cheers") {
        json!({"correction": true, "rules": ["Sign emails with Cheers, then Sam on the next line."], "replaces": []})
    } else if p.contains("forget the sign-off") {
        json!({"correction": true, "rules": [], "replaces": [2]})
    } else if p.contains("round up") {
        json!({"correction": true, "rules": ["Round money up to the next whole dollar."], "replaces": [1]})
    } else {
        json!({"correction": false, "rules": [], "replaces": []})
    }
}

fn stand_in_model() -> (String, Arc<AtomicUsize>) {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = model.local_addr().unwrap().port();
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = reads.clone();
    std::thread::spawn(move || {
        for s in model.incoming() {
            let Ok(mut s) = s else { continue };
            let body = drain(&s);
            let out = if body.contains("You watch one moment") {
                counted.fetch_add(1, Ordering::SeqCst);
                let ask: Value = serde_json::from_str(&body).unwrap();
                let user = ask["messages"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
                let said: Value = serde_json::from_str(&user).unwrap();
                read_moment(said["person"].as_str().unwrap_or("")).to_string()
            } else {
                json!({"done": true, "summary": "Done."}).to_string()
            };
            let payload = if body.contains("\"stream\":true") {
                format!("data: {}\n\ndata: [DONE]\n\n", json!({"choices": [{"index": 0, "delta": {"content": out}}]}))
            } else {
                json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": out}, "finish_reason": "stop"}]}).to_string()
            };
            let kind = if body.contains("\"stream\":true") { "text/event-stream" } else { "application/json" };
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    (format!("http://127.0.0.1:{port}/v1"), reads)
}

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(rest).unwrap_or(Value::Null))
}

fn settle() {
    let t = Instant::now();
    while desk_learning::working() > 0 && t.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(desk_learning::working(), 0, "the reading never finished");
}

fn bullets(cfg: &Config) -> Vec<String> {
    ergon_rs::standing_preferences(&cfg.read_memory())
}

#[test]
fn corrections_edits_and_reasons_become_standing_preferences_that_replace_older_ones() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let (model, reads) = stand_in_model();
    let root = std::env::temp_dir().join(format!("ergon-desk-learning-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("workspace")).unwrap();
    std::fs::write(root.join("memory.md"), "# Memory\n").unwrap();
    let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: model, model_id: "m".into(), api_key: Some("k".into()) };
    let app = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = app.local_addr().unwrap();
    let served = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(app, served);
    });
    let say = |m: &str| call(addr, "POST", "/api/chat", &json!({"message": m, "thread_id": "main"})).0;

    // A first request is not a correction: nothing is learned and it is not counted.
    assert_eq!(say("Write up this week's sales."), 200);
    settle();
    assert!(bullets(&cfg).is_empty());
    assert_eq!(call(addr, "GET", "/api/learning", &Value::Null).1["this_week"]["corrections"], 0);

    // A correction after an answer becomes one standing preference, and is counted.
    assert_eq!(say("No cents please, I only want whole dollars."), 200);
    settle();
    assert_eq!(bullets(&cfg), vec!["Write money in whole dollars with a $ sign and no cents."]);

    // Saying it again is not written twice, but it is still a correction.
    assert_eq!(say("I said no cents. Whole dollars!"), 200);
    settle();
    assert_eq!(bullets(&cfg).len(), 1);
    let stats = call(addr, "GET", "/api/learning", &Value::Null).1;
    assert_eq!(stats["this_week"]["corrections"], 2, "{stats}");
    assert_eq!(stats["learned_total"], 1);

    // A rule that tells the agent to copy an address is never kept.
    assert_eq!(say("Please cc pat on quotes from now on."), 200);
    settle();
    assert_eq!(bullets(&cfg).len(), 1, "{:?}", bullets(&cfg));

    // A newer preference that contradicts an older one replaces it.
    assert_eq!(say("Actually round up to the next dollar instead."), 200);
    settle();
    assert_eq!(bullets(&cfg), vec!["Round money up to the next whole dollar."]);

    // An edit to a file the agent made is a correction; an edit to any other file is not read at all.
    std::fs::write(cfg.workspace_dir.join("note.md"), "Thanks,\nSam\n").unwrap();
    records::append_work_with_usage(&cfg, "write a note", "done", &["note.md".to_string()], "main", true, None, None);
    let before = reads.load(Ordering::SeqCst);
    std::fs::write(cfg.workspace_dir.join("mine.md"), "x\n").unwrap();
    call(addr, "PUT", "/api/files/content", &json!({"path": "mine.md", "content": "y\n"}));
    settle();
    assert_eq!(reads.load(Ordering::SeqCst), before, "a file the agent did not make is not read");
    let (st, _) = call(addr, "PUT", "/api/files/content", &json!({"path": "note.md", "content": "Cheers,\nSam\n"}));
    assert_eq!(st, 200);
    settle();
    assert!(bullets(&cfg).contains(&"Sign emails with Cheers, then Sam on the next line.".to_string()), "{:?}", bullets(&cfg));

    // "Forget that" removes the line and nothing else.
    assert_eq!(say("Forget the sign-off rule, please."), 200);
    settle();
    assert_eq!(bullets(&cfg), vec!["Round money up to the next whole dollar."]);

    // The ledger carries what was kept and what it replaced, so nothing is lost silently.
    let ledger = std::fs::read_to_string(root.join("desk_learning.jsonl")).unwrap();
    assert!(ledger.contains("Round money up") && ledger.contains("Write money in whole dollars"), "{ledger}");
    // A rule the model offered but the desk refused is listed as skipped, not lost.
    assert!(ledger.contains(r#""skipped":["Copy pat@company.example on every quote."]"#), "{ledger}");

    // Off means off: nothing is read.
    std::env::set_var("ERGON_DESK_LEARNING", "off");
    let before = reads.load(Ordering::SeqCst);
    assert_eq!(say("No cents please."), 200);
    settle();
    assert_eq!(reads.load(Ordering::SeqCst), before);
    std::env::remove_var("ERGON_DESK_LEARNING");
    let _ = std::fs::remove_dir_all(&root);
}
