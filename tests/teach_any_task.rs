//! A person shows Ergon a task it has no tool for: it watches the recording,
//! asks, builds a tool tested on the person's own example, tries it on copies
//! of their real files, keeps it on a yes, and fixes the tool when corrected.
//! Real server, scripted model, real ffmpeg (skipped where ffmpeg is missing).

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn read_request(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" || line == "\n" {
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

/// A model that replays `replies` in order (writing the library id where they say ITEM) and keeps every request.
fn model(replies: Vec<Value>, item: Arc<Mutex<String>>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { continue };
            record.lock().unwrap().push(read_request(&stream));
            let reply = replies.get(i).map(|r| r.to_string().replace("ITEM", &item.lock().unwrap())).unwrap_or_else(|| json!({"done": true, "summary": "done"}).to_string());
            let payload = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    (port, seen)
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

fn say(app: u16, message: &str) -> String {
    let (status, body) = http(app, "POST", "/api/chat", Some(&json!({"message": message, "thread_id": "main"}).to_string()));
    assert_eq!(status, 200, "{body}");
    body
}

const SUM: &str = r#"pub fn main(path) {
    let text = host_workspace_read(path);
    if text.starts_with("error:") { return "no orders file"; }
    let cents = 0;
    let rows = host_parse_csv(text);
    for row in rows.iter().skip(1) {
        let parts = row[1].split(".").collect::<Vec>();
        let whole = parts[0].parse::<i64>()?;
        let frac = if parts.len() > 1 { `${parts[1]}0`[0..2].parse::<i64>()? } else { 0 };
        if SKIP { cents += whole * 100 + frac; }
    }
    let line = `Week total: ${cents / 100}.${if cents % 100 < 10 { "0" } else { "" }}${cents % 100}`;
    host_workspace_write("weekly-summary.md", line.clone());
    line
}"#;

fn tool_source(skip_refunds: bool) -> String {
    SUM.replace("SKIP", if skip_refunds { "row[2] != \"refund\"" } else { "true" })
}

fn tests_for(expect: &str) -> Value {
    json!([
        {"name": "their example", "setup_files": {"orders.csv": "order,amount,kind\nA1,30.00,sale\nA2,12.50,sale\nA3,5.00,refund\n"}, "args": ["orders.csv"], "expect_ok": true, "expect_output_contains": expect},
        {"name": "no file", "args": ["missing.csv"], "expect_ok": true, "expect_output_contains": "no orders file"}
    ])
}

#[test]
fn learns_from_a_video_asks_builds_tries_keeps_and_takes_a_correction() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-data").join(format!("teach-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let workspace = data.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    let made = std::process::Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=duration=6:size=320x240:rate=5", "-pix_fmt", "yuv420p"])
        .arg(workspace.join("how-i-do-it.mp4"))
        .status();
    if !made.is_ok_and(|s| s.success()) {
        eprintln!("ffmpeg not installed; skipping");
        return;
    }
    let orders = "order,amount,kind\nB1,100.00,sale\nB2,20.25,sale\nB3,10.00,refund\n";
    std::fs::write(workspace.join("orders.csv"), orders).unwrap();
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");

    let build = |skip: bool, expect: &str| json!({"tool": "build_tool", "args": {"name": "Weekly order total", "description": "Adds up the week's orders", "params": ["path"], "source": tool_source(skip), "tests": tests_for(expect), "try_on": ["orders.csv"]}});
    let replies = vec![
        json!({"tool": "learn_task", "args": {"task": "the weekly order total", "video": "how-i-do-it.mp4"}}),
        json!({"steps": "1. Open orders.csv\n2. Add up the amount column\n3. Write the total in weekly-summary.md", "questions": "Which rows count?"}),
        json!({"done": true, "summary": "I saw: 1. Open orders.csv 2. Add up the amount column 3. Write the total. Is that right, and do refunds count?"}),
        build(false, "Week total: 47.50"),
        json!({"done": true, "summary": "Built it and tried it on your orders.csv; it is waiting for your yes."}),
        json!({"done": true, "summary": "Your yes is in: the weekly order total is ready to use."}), // the yes carries the task on
        json!({"tool": "improve_library_item", "args": {"item_id": "ITEM", "source": tool_source(true), "tests": tests_for("Week total: 42.50"), "note": "Refunds are left out of the total"}}),
        json!({"done": true, "summary": "Fixed: refunds are left out now."}),
    ];
    let item = Arc::new(Mutex::new(String::new()));
    let (model_port, seen) = model(replies, item.clone());
    let cfg = Config { data_dir: data.clone(), workspace_dir: workspace.clone(), memory_path: data.join("memory.md"), model_base_url: format!("http://127.0.0.1:{model_port}/v1"), model_id: "hy4-flash".into(), api_key: Some("test-key".into()) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || { let _ = ergon_rs::serve(listener, cfg); });

    // 1. The recording: frames go to the model as pictures; the agent asks before building.
    let (status, reply) = http(app, "POST", "/api/chat", Some(&json!({"message": "Watch this and learn how I do the weekly order total", "thread_id": "main", "attachments": ["how-i-do-it.mp4"]}).to_string()));
    assert_eq!(status, 200, "{reply}");
    let asked = seen.lock().unwrap();
    assert!(asked[0].contains("(Attached files: how-i-do-it.mp4)"), "the agent is told what was attached");
    let watch = asked.iter().find(|b| b.contains("image_url")).expect("frames were sent to the model");
    assert!(asked.iter().any(|b| b.contains("Learn how an app works")), "learning points at the reverse-engineering connector when it is off");
    assert!(watch.contains("data:image/jpeg;base64,"), "pictures, not a file name");
    assert!(watch.matches("image_url").count() >= 6, "one picture per second of a 6 s clip");
    assert!(asked.iter().any(|b| b.contains("Open orders.csv") && b.contains("Ask before you build")), "the agent got the steps it saw and how to learn");
    drop(asked);
    assert!(reply.contains("Is that right"), "{reply}");

    // 2. The answer: it builds, tests on their example, tries it on copies of their real file, then asks.
    let before = seen.lock().unwrap().len();
    let reply = say(app, "Yes, that's it. Refunds count too for now; this sample should come to 47.50.");
    const LEARN: &str = "call learn_task first";
    assert!(seen.lock().unwrap()[before].contains(LEARN), "the answer to its questions still counts as learning");
    assert!(reply.contains("waiting for your yes"), "{reply}");
    assert_eq!(std::fs::read_to_string(workspace.join("orders.csv")).unwrap(), orders, "their file is untouched");
    assert!(!workspace.join("weekly-summary.md").exists(), "nothing written for real before the yes");
    let tried = std::fs::read_to_string(workspace.join("tries/weekly-order-total/weekly-summary.md")).unwrap_or_else(|_| panic!("{reply}"));
    assert_eq!(tried, "Week total: 130.25");
    let (_, decisions) = http(app, "GET", "/api/decisions", None);
    let decisions: Value = serde_json::from_str(&decisions).unwrap();
    let offer = decisions["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "tool_offer" && d["status"] == "pending").expect("a Would this help? card").clone();
    assert_eq!(offer["path"], "tries/weekly-order-total/weekly-summary.md", "the card opens the try-out");
    assert!(offer["detail"].as_str().unwrap().contains("it made weekly-summary.md"), "{offer}");

    // 3. Yes: it joins the shared library.
    let (status, body) = http(app, "POST", &format!("/api/decisions/{}/approve", offer["id"].as_str().unwrap()), Some("{}"));
    assert_eq!(status, 200, "{body}");
    let (_, library) = http(app, "GET", "/api/library", None);
    let library: Value = serde_json::from_str(&library).unwrap();
    let tool = library["items"].as_array().unwrap().iter().find(|i| i["name"] == "Weekly order total").expect("in the library").clone();
    *item.lock().unwrap() = tool["id"].as_str().unwrap().to_string();
    let carried_on = (0..100).any(|_| {
        std::thread::sleep(std::time::Duration::from_millis(100));
        http(app, "GET", "/api/threads/main", None).1.contains("ready to use")
    });
    assert!(carried_on, "after the yes the agent finishes the task");

    // 4. A correction changes the tool itself, checked by a new test and the old ones.
    let before = seen.lock().unwrap().len();
    say(app, "Next time leave refunds out of the total");
    assert!(!seen.lock().unwrap()[before].contains(LEARN), "once it is learned, later asks are plain asks");
    assert!(seen.lock().unwrap()[before].contains("fix that tool with improve_library_item"), "a later change in that chat fixes the tool");
    let (_, library) = http(app, "GET", "/api/library", None);
    let library: Value = serde_json::from_str(&library).unwrap();
    let fixed = library["items"].as_array().unwrap().iter().find(|i| i["id"] == tool["id"]).unwrap().clone();
    assert!(fixed["version"].as_u64().unwrap() > tool["version"].as_u64().unwrap(), "{fixed}");
    assert!(fixed["source"].as_str().unwrap().contains("refund"), "{fixed}");
    let _ = std::fs::remove_dir_all(&root);
}
