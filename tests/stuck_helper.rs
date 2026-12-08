//! A helper that makes no progress is noticed, put in front of the person, and can be started again or
//! stopped. Real server and swarm; only the model is a script, and the 10 minutes are 2 seconds.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

const NUDGE: &str = "Your last step appears stuck";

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

fn serve_model() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut stream = stream;
                let body = read_request(&stream);
                let write = |path: &str| json!({"tool": "write_file", "args": {"path": path, "content": "x"}});
                let done = json!({"done": true, "summary": "Done."});
                let hang = |secs: u64| std::thread::sleep(Duration::from_secs(secs));
                let helper = ["hangs", "frozen", "slow"].iter().find(|n| body.contains(&format!("BRIEF-{n}"))).filter(|_| !body.contains("HELP-ASK"));
                let reply = match helper {
                    // Silent far past the limit, then tries to act: after a restart or a stop it must not.
                    Some(&name) if name != "slow" && !body.contains(NUDGE) => {
                        hang(8);
                        write(&format!("late-{name}.txt"))
                    }
                    Some(_) if body.contains(NUDGE) && !body.contains("again.txt") => write("again.txt"),
                    Some(&"slow") => {
                        hang(5);
                        done
                    }
                    Some(_) => done,
                    // The latest ask: earlier ones are still in the chat's history.
                    None => match ["hangs", "frozen", "slow"].iter().filter_map(|n| body.rfind(&format!("HELP-ASK {n}")).map(|at| (at, n))).max() {
                        Some((at, name)) if !body[at..].contains(&format!("BRIEF-{name}")) => json!({"tool": "swarm", "args": {"action": "add", "name": name, "brief": format!("BRIEF-{name} tidy the list")}}),
                        _ => done,
                    },
                };
                let payload = json!({"model": "stub", "choices": [{"index": 0, "message": {"role": "assistant", "content": reply.to_string()}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 1, "total_tokens": 11}})
                .to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            });
        }
    });
    port
}

fn wait_for<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    for _ in 0..200 {
        if let Some(v) = found() {
            return v;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("never saw: {what}");
}

#[test]
fn a_stuck_helper_is_shown_and_can_be_started_again_or_stopped() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    std::env::set_var("ERGON_STUCK_SECS", "2");
    let root = std::env::temp_dir().join(format!("ergon-stuck-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: format!("http://127.0.0.1:{}/v1", serve_model()),
        model_id: "stub".into(),
        api_key: Some("test-key".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    let cards = || -> Vec<Value> {
        let (_, b) = http(app, "GET", "/api/decisions", None);
        serde_json::from_str::<Value>(&b).unwrap()["decisions"].as_array().unwrap().iter().filter(|d| d["kind"] == "helper_stuck").cloned().collect()
    };
    let start = |name: &str| -> Value {
        let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": format!("HELP-ASK {name}"), "thread_id": "main"}).to_string()));
        assert_eq!(st, 200, "{b}");
        wait_for("the stuck card", || cards().into_iter().find(|d| d["member"] == name && d["status"] == "pending"))
    };
    let answer = |card: &Value, how: &str| {
        let (st, b) = http(app, "POST", &format!("/api/decisions/{}/{how}", card["id"].as_str().unwrap()), Some("{}"));
        assert_eq!(st, 200, "{b}");
    };
    let swarm = |card: &Value| -> Value {
        let (st, b) = http(app, "GET", &format!("/api/swarms/{}", card["swarm_id"].as_str().unwrap()), None);
        assert_eq!(st, 200, "{b}");
        serde_json::from_str(&b).unwrap()
    };

    let card = start("hangs");
    assert_eq!((card["yes"].as_str(), card["no"].as_str()), (Some("Start it again"), Some("Stop it")));
    assert!(card["summary"].as_str().unwrap().contains("tidy the list"), "the card says what it was doing: {card}");
    let shown = swarm(&card);
    assert!(shown["attention"].as_array().unwrap().iter().any(|a| a["kind"] == "stuck" && a["member"] == "hangs"), "{shown}");
    answer(&card, "approve");
    wait_for("the helper working again", || data.join("workspace/again.txt").exists().then_some(()));

    let card = start("frozen");
    answer(&card, "deny");
    assert_eq!(swarm(&card)["members"]["frozen"]["state"], "stopped", "stopped, not removed: it can be messaged back");

    // Slow but alive: the card goes away by itself once it moves.
    let card = start("slow");
    wait_for("the card set aside", || cards().into_iter().find(|d| d["id"] == card["id"] && d["status"] == "expired"));

    // The abandoned turns have had time to answer: neither acted.
    std::thread::sleep(Duration::from_secs(4));
    assert!(!data.join("workspace/late-hangs.txt").exists() && !data.join("workspace/late-frozen.txt").exists());
    let _ = std::fs::remove_dir_all(&root);
}
