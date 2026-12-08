//! Nobody asks for a tool: a person does the same job three times, the box's own housekeeping notices, their
//! own agent builds a tool from the earlier jobs' real files in the background, and a "Would this help?" card
//! waits with a try-out. Nothing is on, shared or written for real before the yes. Real server, scripted model.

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

/// A model that replays `replies` in order and keeps every request.
fn model(replies: Vec<Value>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { continue };
            record.lock().unwrap().push(read_request(&stream));
            let reply = replies.get(i).map(|r| r.to_string()).unwrap_or_else(|| json!({"done": true, "summary": "done"}).to_string());
            let payload = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    (port, seen)
}

fn http(port: u16, method: &str, path: &str, body: Option<&str>, cookie: &str) -> (u16, String, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nCookie: {cookie}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let start = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    let set = raw.lines().find_map(|l| l.strip_prefix("Set-Cookie: ").or_else(|| l.strip_prefix("set-cookie: "))).map(|c| c.split(';').next().unwrap_or("").to_string()).unwrap_or_default();
    (status, raw[start..].to_string(), set)
}

fn json_of(port: u16, path: &str, cookie: &str) -> Value {
    serde_json::from_str(&http(port, "GET", path, None, cookie).1).unwrap_or(Value::Null)
}

const TOOL: &str = r#"pub fn main(register) {
    let by = host_query_table(`{"path": "${register}", "group_by": ["category"], "aggregates": [{"col": "amount", "fn": "sum", "as": "total"}], "sort": {"col": "category", "dir": "asc"}}`);
    if by.starts_with("error") { return by; }
    host_workspace_write("sales-by-category.csv", by);
    `Wrote sales-by-category.csv\n${by}`
}"#;

// A first try that reads 3.35 as 3.05: the person's own results say otherwise, so no card comes of it.
const WRONG_TOOL: &str = r#"pub fn main(register) {
    host_workspace_write("sales-by-category.csv", "category,total\nbread,7\npastry,3.05\n");
    `Wrote sales-by-category.csv`
}"#;

#[test]
fn repeated_work_becomes_a_tried_tool_waiting_for_a_yes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/test-data").join(format!("notice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");

    let offer = json!({"offer": {"key": "sales-by-category", "kind": "build_tool", "title": "Would this help? Turn each register export into category totals",
        "detail": "It reads a register export and writes the total for each category.", "tool_name": "Sales by category",
        "tool_description": "Takes a register export and writes the total per category", "jobs": [1, 2, 3]}});
    let test = json!([{"name": "their example", "setup_files": {"register.csv": "time,item,category,amount\n07:00,sourdough,bread,4.50\n07:10,croissant,pastry,3.25\n07:20,baguette,bread,2.50\n"},
        "args": ["register.csv"], "expect_ok": true, "expect_output_contains": "bread"}]);
    let replies = vec![
        offer,
        json!({"tool": "learn_task", "args": {"task": "register export to category totals"}}),
        json!({"tool": "read_file", "args": {"path": "register-2026-12-03.csv"}}),
        json!({"tool": "build_tool", "args": {"name": "Sales by category", "description": "Takes a register export and writes the total per category", "params": ["register"], "source": WRONG_TOOL, "tests": test, "try_on": ["register-2026-12-03.csv"]}}),
        json!({"tool": "build_tool", "args": {"name": "Sales by category", "description": "Takes a register export and writes the total per category", "params": ["register"], "source": TOOL, "tests": test, "try_on": ["register-2026-12-03.csv"]}}),
        json!({"done": true, "summary": "Built it; it waits for a yes."}),
        // Next time, after the yes: the person asks again and the agent runs the tool, then names the file it started from.
        json!({"tool": "sales-by-category", "args": {"register": "register-2026-12-04.csv"}}),
        json!({"done": true, "summary": "Saved sales-by-category.csv from register-2026-12-04.csv."}),
        // A coworker's agent reaches for the tool as if it were a connector first.
        json!({"tool": "invoke_connector", "args": {"connector_id": "sales-by-category"}}),
        json!({"tool": "run_plugin_action", "args": {"plugin_id": "sales-by-category", "action": "run"}}),
        json!({"done": true, "summary": "Done."}),
    ];
    let (model_port, seen) = model(replies);
    let cfg = Config { data_dir: data.clone(), workspace_dir: data.join("workspace"), memory_path: data.join("memory.md"), model_base_url: format!("http://127.0.0.1:{model_port}/v1"), model_id: "deepseek-v4.1-flash".into(), api_key: Some("test-key".into()) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || { let _ = ergon_rs::serve(listener, cfg); });

    // The company's first account is its administrator; the work below is hers.
    let (status, body, cookie) = http(app, "POST", "/api/auth/setup", Some(&json!({"username": "ada", "password": "AdminPassword!123", "display_name": "Ada"}).to_string()), "");
    assert_eq!(status, 201, "{body}");
    let me = serde_json::from_str::<Value>(&body).unwrap()["user"]["person_id"].as_str().unwrap().to_string();
    let person = data.join("people").join(&me);
    let workspace = person.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    // Three days of the same job, done by hand: the export, and the totals the agent made from it.
    let mut entries = Vec::new();
    for d in 1..=3 {
        let register = format!("register-2026-12-0{d}.csv");
        let made = format!("sales-by-category-2026-12-0{d}.csv");
        std::fs::write(workspace.join(&register), format!("time,item,category,amount\n07:00,sourdough,bread,4.50\n07:10,croissant,pastry,3.{d}5\n07:20,baguette,bread,2.50\n")).unwrap();
        std::fs::write(workspace.join(&made), format!("category,total\nbread,7.00\npastry,3.{d}5\n")).unwrap();
        entries.push(json!({"ts": 1_000 + d, "task": format!("Total the sales per category in {register} and save it as {made}."), "summary": format!("Wrote {made}: bread 7.00, pastry 3.{d}5."), "files": [made], "thread_id": "main", "finished": true, "answered": false}));
    }
    std::fs::write(person.join("work.json"), json!({"entries": entries}).to_string()).unwrap();


    // The housekeeping pass (the one the heartbeat runs hourly) looks at the work; nobody asked for anything.
    let before = json_of(app, "/api/library", &cookie)["items"].as_array().unwrap().len();
    let (status, body, _) = http(app, "POST", "/api/improve/library/run", Some("{}"), &cookie);
    assert_eq!(status, 200, "{body}");
    let card = (0..300)
        .find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            json_of(app, "/api/decisions", &cookie)["decisions"].as_array().and_then(|a| a.iter().find(|d| d["kind"] == "tool_offer" && d["status"] == "pending").cloned())
        })
        .unwrap_or_else(|| panic!("no card; the model was asked: {:#?}", seen.lock().unwrap().iter().map(|r| r.chars().take(600).collect::<String>()).collect::<Vec<_>>()));

    let asked = seen.lock().unwrap().clone();
    assert!(asked[0].contains("existing_tools") && asked[0].contains("\\\"n\\\":1"), "the model sees numbered jobs and what the company already has");
    assert!(!asked[0].contains("\\\"source\\\""), "it is no longer asked to write a program blind");
    assert!(asked[1].contains("Ergon, working on its own") && asked[1].contains("register-2026-12-03.csv") && asked[1].contains("Do not do the job again"), "the person's own agent gets the earlier jobs");
    assert!(asked.iter().any(|r| r.contains("does not agree with your person's own earlier result") && r.contains("lacks 3.35")), "a try-out that disagrees with their own result is sent back, not offered");
    assert_eq!(card["summary"], "Would this help? New tool: Sales by category");
    assert!(card["detail"].as_str().unwrap().contains("Tried on copies of your files"), "{card}");
    assert_eq!(card["path"], "tries/sales-by-category/sales-by-category.csv", "the card opens the try-out");
    assert_eq!(card["thread_id"], "", "no chat to carry on in after the yes");
    assert!(std::fs::read_to_string(workspace.join("tries/sales-by-category/sales-by-category.csv")).unwrap().contains("bread"));

    // One notice for the card, not two. The card is saved a moment before its notice, so wait for the notice.
    let told = |notes: &Value| notes["notifications"].as_array().unwrap().iter().filter_map(|n| n["title"].as_str()).filter(|t| t.starts_with("Would this help? New tool")).count();
    for _ in 0..100 {
        if told(&json_of(app, "/api/notifications", &cookie)) > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(500)); // time for a wrong second one
    let notes = json_of(app, "/api/notifications", &cookie);
    assert_eq!(told(&notes), 1, "{notes}");

    // The build is Ergon's own housekeeping: it leaves nothing in the person's work log, Today or quality bars.
    let work = std::fs::read_to_string(person.join("work.json")).unwrap();
    assert!(!work.contains("working on its own"), "{work}");
    let brief = json_of(app, "/api/brief", &cookie);
    assert!(!brief.to_string().contains("working on its own"), "no trace of the build in Today: {brief}");
    for file in ["hindsight_bank.json", "quality_bars.json"] {
        let kept = std::fs::read_to_string(person.join(file)).unwrap_or_default();
        assert!(!kept.contains("working on its own"), "{file} keeps no trace of the build: {kept}");
    }
    assert_eq!(brief["pending_offers"], json!([]), "a job that makes a file gets the tool card, not also a one-tap app: {brief}");

    // Nothing is on, shared or written for real before the yes.
    assert_eq!(json_of(app, "/api/library", &cookie)["items"].as_array().unwrap().len(), before);
    assert!(!workspace.join("sales-by-category.csv").exists());

    // Ergon's own build is not the person's work: a second pass finds nothing new to look at.
    let calls = seen.lock().unwrap().len();
    http(app, "POST", "/api/improve/library/run", Some("{}"), &cookie);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(seen.lock().unwrap().len(), calls, "no new look until three new jobs");

    // The yes puts it in the library and starts nothing else.
    let (status, body, _) = http(app, "POST", &format!("/api/decisions/{}/approve", card["id"].as_str().unwrap()), Some("{}"), &cookie);
    assert_eq!(status, 200, "{body}");
    assert!(json_of(app, "/api/library", &cookie)["items"].as_array().unwrap().iter().any(|i| i["name"] == "Sales by category"));
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!(seen.lock().unwrap().len(), calls, "the yes does not start a run");

    // Next time the person asks, the tool does it in one step. The answer may name the file the tool read
    // (it read nothing itself, the tool did) without a false "this run did not write" note.
    std::fs::write(workspace.join("register-2026-12-04.csv"), "time,item,category,amount\n07:00,sourdough,bread,4.50\n07:10,croissant,pastry,3.40\n").unwrap();
    let (status, body, _) = http(app, "POST", "/api/chat", Some(&json!({"message": "Category totals for register-2026-12-04.csv please, the usual.", "thread_id": "main"}).to_string()), &cookie);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("Wrote sales-by-category.csv") && body.contains("pastry,3.4"), "the library tool ran: {body}");
    assert!(!body.contains("did not write"), "naming the file the tool read is not a claim it wrote it: {body}");
    let next_time = seen.lock().unwrap().iter().find(|r| r.contains("Category totals for register-2026-12-04.csv please")).cloned().unwrap_or_default();
    assert!(next_time.contains("YOUR SUITE ALREADY HAS A TOOL FOR THIS TASK") && next_time.contains("sales-by-category"), "the tool that fits is named first, not left to be found");
    let (status, body, _) = http(app, "POST", "/api/chat", Some(&json!({"message": "Same for register-2026-12-04.csv, with the shared tool.", "thread_id": "main"}).to_string()), &cookie);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("call it by its own name, sales-by-category"), "a tool tried as a connector is pointed back to its name: {body}");
    assert!(body.matches("call it by its own name, sales-by-category").count() >= 2, "so is one tried as an app: {body}");
    let _ = std::fs::remove_dir_all(&root);
}
