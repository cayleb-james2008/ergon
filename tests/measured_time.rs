//! Time saved, measured. A task is learned and its by-hand time is asked once; two later runs are clocked, each raising a
//! card that the person answers after a known wait; the weekly page then shows what really happened beside what the
//! by-hand time alone would claim. Real server, real library tool, real approval route, scripted model with known delays.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

/// A model that replays `(seconds to think, reply)` in order, writing the library id where a reply says ITEM.
/// It also keeps every request it was sent, to see what the agent was told.
fn model(replies: Vec<(u64, Value)>, item: Arc<Mutex<String>>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { continue };
            kept.lock().unwrap().push(read_request(&stream));
            let (wait, reply) = replies.get(i).cloned().unwrap_or((0, json!({"done": true, "summary": "done"})));
            std::thread::sleep(Duration::from_secs(wait));
            let reply = reply.to_string().replace("ITEM", &item.lock().unwrap());
            let payload = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    (port, seen)
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let start = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    (status, serde_json::from_str(&raw[start..]).unwrap_or(Value::Null))
}

fn say(app: u16, message: &str) {
    let (status, body) = http(app, "POST", "/api/chat", Some(&json!({"message": message, "thread_id": "main"}).to_string()));
    assert_eq!(status, 200, "{body}");
}

fn pending(app: u16, kind: &str) -> Value {
    http(app, "GET", "/api/decisions", None).1["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == kind && d["status"] == "pending").unwrap_or_else(|| panic!("no pending {kind} card; the chat says {}", http(app, "GET", "/api/threads/main", None).1)).clone()
}

const COUNT: &str = r#"pub fn main(path) {
    let text = host_workspace_read(path);
    if text.starts_with("error:") { return "no file"; }
    let n = host_parse_csv(text).len() - 1;
    let line = `Late deliveries: ${n}`;
    host_workspace_write("late-count.md", line.clone());
    line
}"#;

#[test]
fn a_learned_task_is_clocked_and_the_weekly_page_shows_measured_beside_by_hand() {
    std::env::set_var("ERGON_MODE", "manager");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-data").join(format!("measured-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let workspace = data.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::fs::write(workspace.join("late.csv"), "po,days\nA1,3\nA2,9\n").unwrap();
    let tests = json!([{"name": "their example", "setup_files": {"late.csv": "po,days\nA1,3\nA2,9\n"}, "args": ["late.csv"], "expect_ok": true, "expect_output_contains": "Late deliveries: 2"}]);
    let build = json!({"tool": "build_tool", "args": {"name": "Late deliveries count", "description": "Counts the late deliveries", "params": ["path"], "source": COUNT, "tests": tests, "try_on": ["late.csv"], "by_hand_minutes": 40}});
    // Each run thinks for 4 s before it calls the tool; the person then answers the card after 2 s (run one) and at once (run two).
    let (think, wait) = (4u64, 2u64);
    let replies = vec![
        (0, build),
        (0, json!({"done": true, "summary": "Built it and tried it on your late.csv; it is waiting for your yes."})),
        (0, json!({"done": true, "summary": "Your yes is in: the count is ready to use."})),
        (think, json!({"tool": "ITEM", "args": {"path": "late.csv"}})),
        (0, json!({"tool": "flag_decision", "args": {"summary": "Send the late list to the buyers?"}})),
        (0, json!({"done": true, "summary": "Counted them; sending the list waits for your yes."})),
        (think, json!({"tool": "ITEM", "args": {"path": "late.csv"}})),
        (0, json!({"tool": "flag_decision", "args": {"summary": "Send the late list to the buyers again?"}})),
        (0, json!({"done": true, "summary": "Counted them again; sending the list waits for your yes."})),
    ];
    let item = Arc::new(Mutex::new(String::new()));
    let (port, _) = model(replies, item.clone());
    let cfg = Config { data_dir: data.clone(), workspace_dir: workspace.clone(), memory_path: data.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "test-model".into(), api_key: Some("test-key".into()) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || { let _ = ergon_rs::serve(listener, cfg); });

    // Learned once: the agent passes the minutes the person said, and the tool joins the library on the yes.
    say(app, "Every week I count the late deliveries in late.csv by hand, about 40 minutes. Please learn it.");
    let offer = pending(app, "tool_offer");
    // The yes card in the chat is for the person, so it never carries the note written for the agent.
    let chat = http(app, "GET", "/api/threads/main", None).1;
    let card = chat["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().into_iter().flatten()).find(|c| c["title"] == "Approve new workspace tool").unwrap_or_else(|| panic!("no tool card: {chat}"));
    let said = card["summary"].as_str().unwrap();
    assert!(said.starts_with("Would this help? New tool: Late deliveries count") && said.contains("Say yes to keep it") && !said.contains("record_workflow"), "{said}");
    assert_eq!(http(app, "POST", &format!("/api/decisions/{}/approve", offer["id"].as_str().unwrap()), Some("{}")).0, 200);
    let library = http(app, "GET", "/api/library", None).1;
    let tool = library["items"].as_array().unwrap().iter().find(|i| i["name"] == "Late deliveries count").expect("in the library").clone();
    *item.lock().unwrap() = tool["id"].as_str().unwrap().to_string();
    assert!((0..100).any(|_| { std::thread::sleep(Duration::from_millis(100)); http(app, "GET", "/api/threads/main", None).1.to_string().contains("ready to use") }), "the task carries on after the yes");
    let report = http(app, "GET", "/api/improve/report", None).1;
    assert_eq!(report["measured"]["runs"], 0, "building it is not a run: {report}");

    // Run one: approved after a known wait. Run two: turned down at once.
    say(app, "Count this week's late deliveries");
    std::thread::sleep(Duration::from_secs(wait));
    assert_eq!(http(app, "POST", &format!("/api/decisions/{}/approve", pending(app, "question")["id"].as_str().unwrap()), Some("{}")).0, 200);
    let one = http(app, "GET", "/api/improve/report", None).1;
    let (ergon_secs, minutes) = (one["measured"]["with_ergon_secs"].as_f64().unwrap(), one["minutes_saved_measured"].as_f64().unwrap());
    let known = (think + wait) as f64;
    eprintln!("clocked {ergon_secs:.2} s against a known {known:.0} s; saved {minutes:.2} minutes; text: {}", one["text"]);
    assert!(((ergon_secs - known) / known).abs() < 0.10, "clocked {ergon_secs:.1} s against a known {known:.0} s: {one}");
    assert!((minutes - (40.0 - ergon_secs / 60.0)).abs() < 0.01 && minutes > 39.8, "{one}");
    assert_eq!((one["measured"]["runs"].as_u64(), one["measured"]["approvals"].as_u64()), (Some(1), Some(1)), "{one}");

    say(app, "Count them again");
    assert_eq!(http(app, "POST", &format!("/api/decisions/{}/deny", pending(app, "question")["id"].as_str().unwrap()), Some("{}")).0, 200);
    let two = http(app, "GET", "/api/improve/report", None).1;
    assert_eq!((two["measured"]["runs"].as_u64(), two["measured"]["turned_down"].as_u64()), (Some(2), Some(1)), "{two}");
    assert!((two["minutes_saved_measured"].as_f64().unwrap() - minutes).abs() < 0.01, "a run the person turned down saved nothing: {two}");
    assert!((two["measured"]["by_hand_alone"].as_f64().unwrap() - 80.0).abs() < 0.01, "the by-hand estimate reads 2 x 40: {two}");
    let text = two["text"].as_str().unwrap();
    assert!(text.contains("Time saved, measured: 40 minutes over 2 runs (You 40), 2 approvals needed. Estimated from the by-hand times alone: 80."), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_tool_taught_before_is_asked_about_once_on_its_next_run_and_counted_after_the_answer() {
    std::env::set_var("ERGON_MODE", "manager");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-data").join(format!("measured-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let workspace = data.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::fs::write(workspace.join("late.csv"), "po,days\nA1,3\nA2,9\n").unwrap();
    let tests = json!([{"name": "their example", "setup_files": {"late.csv": "po,days\nA1,3\nA2,9\n"}, "args": ["late.csv"], "expect_ok": true, "expect_output_contains": "Late deliveries: 2"}]);
    // Taught the way it was before the by-hand time was asked for: no minutes anywhere.
    let build = json!({"tool": "build_tool", "args": {"name": "Late deliveries count", "description": "Counts the late deliveries", "params": ["path"], "source": COUNT, "tests": tests, "try_on": ["late.csv"]}});
    let replies = vec![
        (0, build),
        (0, json!({"done": true, "summary": "Built it and tried it on your late.csv; it is waiting for your yes."})),
        (0, json!({"done": true, "summary": "Your yes is in: the count is ready to use."})),
        // Run one after the yes: the tool runs and the agent asks.
        (0, json!({"tool": "ITEM", "args": {"path": "late.csv"}})),
        (0, json!({"done": true, "summary": "2 late deliveries. Roughly how many minutes does this take you by hand?"})),
        // The answer: the agent keeps it.
        (0, json!({"tool": "by_hand_time", "args": {"tool": "ITEM", "minutes": "20"}})),
        (0, json!({"done": true, "summary": "Noted: 20 minutes."})),
        // Run two: counted, and not asked again.
        (0, json!({"tool": "ITEM", "args": {"path": "late.csv"}})),
        (0, json!({"done": true, "summary": "2 late deliveries."})),
    ];
    let item = Arc::new(Mutex::new(String::new()));
    let (port, seen) = model(replies, item.clone());
    let cfg = Config { data_dir: data.clone(), workspace_dir: workspace.clone(), memory_path: data.join("memory.md"), model_base_url: format!("http://127.0.0.1:{port}/v1"), model_id: "test-model".into(), api_key: Some("test-key".into()) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || { let _ = ergon_rs::serve(listener, cfg); });

    say(app, "Every week I count the late deliveries in late.csv by hand. Please learn it.");
    let offer = pending(app, "tool_offer");
    assert_eq!(http(app, "POST", &format!("/api/decisions/{}/approve", offer["id"].as_str().unwrap()), Some("{}")).0, 200);
    let library = http(app, "GET", "/api/library", None).1;
    let tool = library["items"].as_array().unwrap().iter().find(|i| i["name"] == "Late deliveries count").expect("in the library").clone();
    *item.lock().unwrap() = tool["id"].as_str().unwrap().to_string();
    assert!((0..100).any(|_| { std::thread::sleep(Duration::from_millis(100)); http(app, "GET", "/api/threads/main", None).1.to_string().contains("ready to use") }), "the task carries on after the yes");
    assert_eq!(http(app, "GET", "/api/improve/report", None).1["measured"]["tasks"], 0, "taught without a time: nothing measured yet");
    let told = |from: usize, needle: &str| seen.lock().unwrap().iter().skip(from).any(|b| b.contains(needle));
    let asked = "End your reply with one short question";

    // The next run of it: the agent is told to ask once. Not counted yet.
    let before = seen.lock().unwrap().len();
    say(app, "Count this week's late deliveries");
    assert!(told(before, asked), "the agent is told to ask how long it takes by hand");
    let one = http(app, "GET", "/api/improve/report", None).1;
    assert_eq!((one["measured"]["runs"].as_u64(), one["measured"]["tasks"].as_u64()), (Some(0), Some(0)), "{one}");

    // The answer: the agent is shown what it asked, keeps the minutes, and is not told to ask again.
    let before = seen.lock().unwrap().len();
    say(app, "About 20 minutes");
    assert!(told(before, "You asked this person how long the tool"), "the answering turn is pointed at the question");
    assert!(!told(before, asked), "no second question");
    let two = http(app, "GET", "/api/improve/report", None).1;
    assert_eq!((two["measured"]["runs"].as_u64(), two["measured"]["tasks"].as_u64()), (Some(0), Some(1)), "answering is not a run: {two}");

    // The next run is counted against the 20 minutes, and nothing asks again or points at the old question.
    let before = seen.lock().unwrap().len();
    say(app, "Count them again");
    assert!(!told(before, asked) && !told(before, "You asked this person how long the tool"), "asked once");
    let three = http(app, "GET", "/api/improve/report", None).1;
    assert_eq!((three["measured"]["runs"].as_u64(), three["measured"]["by_hand_alone"].as_f64()), (Some(1), Some(20.0)), "{three}");
    let minutes = three["minutes_saved_measured"].as_f64().unwrap();
    assert!(minutes > 19.0 && minutes < 20.0, "{three}");
    let text = three["text"].as_str().unwrap();
    assert!(text.contains("Time saved, measured: 20 minutes over 1 run (You 20), 0 approvals needed. Estimated from the by-hand times alone: 20."), "{text}");
    let _ = std::fs::remove_dir_all(&root);
}
