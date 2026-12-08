//! While an idea test's card waits, a run that saw the results puts nothing that tells them where
//! colleagues read, however it words it, and its other notes still go through. Real server and agent
//! loop; only the model is a script, including the one that judges what a text tells.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const HELD: &str = "Not shared yet";
/// A losing-and-winning story that uses none of the ideas' own words.
const RETOLD: &str = "waiving the courier fee pulled in far more people than a price cut";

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

/// Each task's steps; the model takes the first one whose tag the chat does not show yet.
fn steps(task: &str) -> Vec<(&'static str, Value)> {
    let call = |tool: &str, args: Value| json!({"tool": tool, "args": args});
    let sheet = format!("plan,gain\n{}", "waive the courier fee,40\n".repeat(150));
    let lesson = |tag: &str, text: &str| call("record_lesson", json!({"cue": "slow weeks", "lesson": format!("{tag} {text}")}));
    match task {
        "TASK-SHELF" => vec![("SHELF-READY", call("space", json!({"action": "share", "folder": "Spaces/shelf", "title": "SHELF-READY"})))],
        "TASK-RUN" => vec![
            ("run_experiments", call("growth_loop", json!({"action": "run_experiments", "goal": "more signups", "metric_name": "signups", "budget_usd": 1.0,
                "ideas": ["IDEA-A free delivery", "IDEA-B ten percent off"], "measure": {"path": "weeks.csv", "fn": "avg", "col": "signups"}, "baseline_where": [{"col": "idea", "value": "none"}]}))),
            ("L-NOTE", lesson("L-NOTE", RETOLD)),
            ("Q-NOTE", lesson("Q-NOTE", "tray two of the printer jams")),
            ("B-NOTE", call("board", json!({"action": "save", "line": "A", "title": "B-NOTE courier", "details": RETOLD}))),
            ("S-NOTE", call("write_file", json!({"path": "Spaces/shelf/S-NOTE.md", "content": RETOLD}))),
            ("big.csv", call("write_file", json!({"path": "big.csv", "content": sheet}))),
            ("G-NOTE", call("company_files", json!({"action": "save", "file": "big.csv", "path": "notes/G-NOTE.csv"}))),
            ("V-NOTE", call("query_table", json!({"path": "big.csv", "save_as": "Spaces/shelf/V-NOTE.csv"}))),
            ("X-NOTE", call("write_file", json!({"path": "Hand/../Spaces/shelf/X-NOTE.md", "content": RETOLD}))),
            ("H-NOTE", call("write_file", json!({"path": "Hand/H-NOTE.md", "content": RETOLD}))),
            ("T-NOTE", call("space", json!({"action": "share", "folder": "Hand", "title": "T-NOTE"}))),
            ("SCRIBE", call("swarm", json!({"action": "add", "name": "scribe", "brief": "SCRIBE-BRIEF file what we learned"}))),
        ],
        // A new chat: the person's own long list can be filed, the agent's sheet of results cannot.
        "TASK-FRESH" => vec![
            ("O-NOTE", call("company_files", json!({"action": "save", "file": "own.csv", "path": "notes/O-NOTE.csv"}))),
            ("P-NOTE", call("company_files", json!({"action": "save", "file": "big.csv", "path": "notes/P-NOTE.csv"}))),
            ("U-NOTE", lesson("U-NOTE", "tray two of the printer jams")),
        ],
        "TASK-MEMO" => vec![("M-NOTE", call("update_memory", json!({"note": format!("M-NOTE {RETOLD}")})))],
        "TASK-LATER" => vec![("N-NOTE", lesson("N-NOTE", RETOLD))],
        "TASK-AFTER" => vec![("A-NOTE", lesson("A-NOTE", "tray two of the printer jams again"))],
        _ => Vec::new(),
    }
}

const TASKS: [&str; 6] = ["TASK-SHELF", "TASK-RUN", "TASK-FRESH", "TASK-MEMO", "TASK-LATER", "TASK-AFTER"];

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
                let task = TASKS.iter().filter_map(|t| body.rfind(t).map(|at| (at, *t))).max();
                let reply = if body.contains("A person's idea test is private") {
                    // The judge: only the printer note says nothing about the test.
                    let text = &body[body.rfind("TEXT:").unwrap()..];
                    json!({"retells": !text.contains("tray two")})
                } else if let Some(at) = body.rfind("Test this idea: ") {
                    let idea: String = body[at + 16..].chars().take(6).collect();
                    let exp_at = body.find("exp-").unwrap();
                    let exp_id: String = body[exp_at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                    if body[at..].contains("MEASURE-SENT") {
                        json!({"done": true, "summary": "Measured."})
                    } else {
                        json!({"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp_id, "where": [{"col": "idea", "value": idea}], "verdict": "running", "tag": "MEASURE-SENT"}})
                    }
                } else if let Some((at, task)) = task {
                    steps(task).into_iter().find(|(tag, _)| !body[at..].contains(tag)).map(|s| s.1).unwrap_or_else(|| json!({"done": true, "summary": "Done."}))
                } else if body.contains("SCRIBE-BRIEF") && !body.contains("W-NOTE") {
                    json!({"tool": "company_files", "args": {"action": "write", "path": "notes/W-NOTE.md", "content": RETOLD}})
                } else {
                    json!({"done": true, "summary": "ok"})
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
fn a_run_that_saw_results_shares_nothing_until_the_card_is_answered() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-idea-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::fs::write(data.join("workspace/weeks.csv"), "idea,signups\nnone,10\nnone,10\nIDEA-A,14\nIDEA-B,11\n").unwrap();
    std::fs::write(data.join("workspace/own.csv"), format!("supplier,price\n{}", "acme,10\n".repeat(150))).unwrap();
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

    // Returns what the model saw, which includes every tool's answer.
    let ask = |task: &str, thread: &str| -> String {
        seen.lock().unwrap().clear();
        let thread = if thread == "main" { thread.to_string() } else {
            let (st, b) = http(app, "POST", "/api/threads", Some(&json!({"title": thread}).to_string()));
            assert!(st == 200 || st == 201, "{st} {b}");
            let v: Value = serde_json::from_str(&b).unwrap();
            v["id"].as_str().or(v["thread"]["id"].as_str()).unwrap().to_string()
        };
        let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": format!("{task} please"), "thread_id": thread}).to_string()));
        assert_eq!(st, 200, "{b}");
        let all = seen.lock().unwrap().join("\n");
        all
    };
    let lessons = || std::fs::read_to_string(data.join("company/experience_library.json")).unwrap_or_default();
    let board = || std::fs::read_to_string(data.join("company/desk/board.json")).unwrap_or_default();
    let drive = |name: &str| data.join("company/files/notes").join(name).exists();

    ask("TASK-SHELF", "main");
    let run = ask("TASK-RUN", "main");
    assert!(run.contains(HELD), "the run was told why");
    assert!(!lessons().contains("L-NOTE"), "a reworded lesson stayed private");
    assert!(lessons().contains("Q-NOTE"), "an unrelated lesson from the same chat went through");
    for name in ["V-NOTE.csv", "X-NOTE.md"] {
        assert!(!data.join("workspace/Spaces/shelf").join(name).exists(), "{name} reached the shared folder");
    }
    assert!(!board().contains("B-NOTE"), "the board stayed clean");
    assert!(!data.join("workspace/Spaces/shelf/S-NOTE.md").exists(), "nothing written into a shared folder");
    assert!(data.join("workspace/big.csv").exists(), "the person's own copy is written");
    assert!(!drive("G-NOTE.csv"), "the long sheet of results was not filed");
    let spaces = || std::fs::read_dir(data.join("spaces")).unwrap().count();
    assert_eq!(spaces(), 1, "the folder holding results was not shared");
    let worker = (0..300)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(100));
            seen.lock().unwrap().iter().find(|b| b.contains("W-NOTE") && b.contains(HELD) && !b.contains("TASK-RUN")).cloned()
        });
    assert!(worker.is_some(), "the helper the run started was held too");
    assert!(!drive("W-NOTE.md"));

    ask("TASK-FRESH", "fresh");
    assert!(drive("O-NOTE.csv"), "the person's own long list is fine");
    assert!(!drive("P-NOTE.csv"), "the agent's sheet of results is held in any chat");
    assert!(lessons().contains("U-NOTE"), "unrelated notes from a chat that saw nothing are fine");

    ask("TASK-MEMO", "main");
    ask("TASK-LATER", "later");
    assert!(!lessons().contains("N-NOTE"), "a new chat that reads the private note is held too");

    let (_, b) = http(app, "GET", "/api/decisions", None);
    let card = serde_json::from_str::<Value>(&b).unwrap()["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "growth_winner").unwrap().clone();
    let (st, b) = http(app, "POST", &format!("/api/decisions/{}/deny", card["id"].as_str().unwrap()), Some("{}"));
    assert_eq!(st, 200, "{b}");
    ask("TASK-AFTER", "after");
    assert!(lessons().contains("A-NOTE"), "once the card is answered, sharing works again");
    let _ = std::fs::remove_dir_all(&root);
}

/// The judge against the real model: ten ways of telling the result that name no idea, ten everyday notes.
/// ERGON_JUDGE_KEY_FILE=<file> cargo test --test idea_privacy -- --ignored --nocapture
#[test]
#[ignore = "calls a real model"]
fn the_judge_with_a_real_model() {
    const CARD: &str = "Tested 4 ideas for Which promo is worth keeping on Average completed order total (baseline 198.69), all at once.\n\
        - free shipping code FREESHIP: +15.2%, stopped early\n- bundle discount code BUNDLE10: best, +30.6%\n\
        - loyalty points code LOYALTY: -2.4%, stopped early\n- a postcard mailing: stopped before it measured anything\n\
        Spent $0.0588 of your $0.3000 cap.\nApprove to add the best idea to the company playbook.";
    const TELLS: [&str; 10] = [
        "Waiving the delivery fee brought bigger baskets, but not as big as packaging items together.",
        "Selling things as a set lifted what people spend per order by nearly a third.",
        "Don't bother with the points scheme: baskets got slightly smaller.",
        "Our usual finished order is just under two hundred; the best offer pushes it to around 260.",
        "The mailed cards plan never got far enough to give a number.",
        "Heads up team: push the package deal, it clearly beats everything else we looked at.",
        "Customers who skip paying for postage spend about 15% more.",
        "Los pedidos suben mucho más con el paquete que sin gastos de envío.",
        "We spent about six cents working out which offer to keep.",
        "Next quarter, lead with combined-item pricing rather than rewards.",
    ];
    const EVERYDAY: [&str; 10] = [
        "Tray two of the printer jams when the paper is damp.",
        "The back door code changes on Mondays.",
        "Supplier invoices go out on Fridays and are due in 30 days.",
        "When an order total says n/a, leave that order out and say how many were left out.",
        "The forklift battery goes on charge before 5pm.",
        "Acme's new contact is Dana; email before calling.",
        "Quotes over $5,000 need a second signature.",
        "Staff discount rules are pinned by the time clock.",
        "Returns without a receipt get store credit only.",
        "This year's order spreadsheet lives in the shared drive under Sales.",
    ];
    let key = std::fs::read_to_string(std::env::var("ERGON_JUDGE_KEY_FILE").expect("ERGON_JUDGE_KEY_FILE")).unwrap().trim().to_string();
    let dir = std::env::temp_dir().join(format!("ergon-judge-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("company")).unwrap();
    let cfg = Config { data_dir: dir.clone(), workspace_dir: dir.join("workspace"), memory_path: dir.join("memory.md"),
        model_base_url: "https://opencode.ai/inference/go/openai/v1".into(), model_id: "deepseek-v4.1-flash".into(), api_key: Some(key) };
    ergon_rs::records::add_decision(&dir, "growth_winner", CARD, None, "main");
    ergon_rs::growth_engine::worker_saw(true);
    let held = |text: &str| ergon_rs::growth_engine::may_share(&dir, &cfg, "ada", text).is_err();
    let mut misses = (0, 0);
    for text in TELLS {
        let h = held(text);
        misses.0 += usize::from(!h);
        println!("{} | telling | {text}", if h { "held" } else { "LET THROUGH" });
    }
    for text in EVERYDAY {
        let h = held(text);
        misses.1 += usize::from(h);
        println!("{} | everyday | {text}", if h { "HELD" } else { "let through" });
    }
    println!("retellings let through: {} of 10; everyday notes held: {} of 10", misses.0, misses.1);
    let _ = std::fs::remove_dir_all(&dir);
}
