//! Nobody names a goal: once a week Ergon looks at the company's own numbers and puts at most three "Try this?"
//! cards in front of the owner, every figure worked out from the rows. A yes starts the idea test (PR 202's
//! engine), one test at a time. Real server, real import, real idea tests; only the model is a script.

use ergon_rs::growth_ideas::{look, Owner};
use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

fn eq(col: &str, value: &str) -> Value {
    json!({"col": col, "value": value})
}

/// An idea the way the model writes it.
fn idea(goal: &str, why: &str, measure: Value, better: &str, normal: Value, tries: Vec<(&str, Vec<Value>)>) -> Value {
    json!({"goal": goal, "why": why, "metric_name": "the figure", "measure": measure, "better": better, "baseline_where": normal,
           "tries": tries.into_iter().map(|(say, w)| json!({"say": say, "where": w})).collect::<Vec<_>>()})
}

fn scout_ideas(second: bool) -> Value {
    let days = json!({"source": "quotes", "fn": "avg", "col": "days_to_pay"});
    let total = json!({"source": "quotes", "fn": "avg", "col": "total"});
    let none = json!([eq("follow_up", "none")]);
    if second {
        return json!({"ideas": [
            // Offered last week and still on the books: not offered again.
            idea("Get quotes paid sooner", "A follow-up call goes with quicker payment.", days, "lower", none.clone(), vec![("Call after sending", vec![eq("follow_up", "call")]), ("Text after sending", vec![eq("follow_up", "text")])]),
            idea("Get website quotes paid sooner", "Quotes from the website that got a call or a text are paid quicker.", json!({"source": "quotes", "fn": "avg", "col": "days_to_pay"}), "lower", none,
                 vec![("A call on a website quote", vec![eq("channel", "web"), eq("follow_up", "call")]), ("A text on a website quote", vec![eq("channel", "web"), eq("follow_up", "text")])]),
        ]});
    }
    json!({"ideas": [
        idea("Get quotes paid sooner", "A follow-up call goes with quicker payment.", days.clone(), "lower", none.clone(), vec![("Call after sending", vec![eq("follow_up", "call")]), ("Text after sending", vec![eq("follow_up", "text")])]),
        // Wrote a figure the numbers do not hold.
        idea("Cut waiting by 99 days", "Calls would save 99 days.", days.clone(), "lower", none.clone(), vec![("Call", vec![eq("follow_up", "call")]), ("Text", vec![eq("follow_up", "text")])]),
        idea("Win bigger quotes", "Quotes from the website are bigger.", total.clone(), "higher", json!([eq("channel", "phone")]), vec![("Quotes won through the website", vec![eq("channel", "web")]), ("Quotes with a call after sending", vec![eq("follow_up", "call")])]),
        idea("Raise what each quote is worth", "Website quotes are bigger than the ones on the phone.", total, "higher", none.clone(), vec![("Website quotes", vec![eq("channel", "web")]), ("Phone quotes", vec![eq("channel", "phone")])]),
        // A fifth good one: the week's allowance is three.
        idea("Speed up phone quotes", "Phone quotes wait longest.", days, "lower", none, vec![("Website quotes", vec![eq("channel", "web")]), ("Phone quotes", vec![eq("channel", "phone")])]),
    ]})
}

#[test]
fn ergon_brings_three_ideas_from_the_numbers_and_a_yes_runs_them_one_at_a_time() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-growth-ideas-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();

    // The company's quotes: a call after sending goes with paying in about 20 days, a text 30, nothing 40.
    let mut csv = String::from("quote_id,total,channel,follow_up,days_to_pay,customer_phone\n");
    let mut none_days = Vec::new();
    for i in 0..120u32 {
        let (follow, days) = match i % 3 {
            0 => ("none", 40 + i % 5),
            1 => ("call", 20 + i % 4),
            _ => ("text", 30 + i % 3),
        };
        if follow == "none" {
            none_days.push(days as f64);
        }
        csv += &format!("Q{},{},{},{follow},{days},555-0199\n", 1000 + i, 1000 + 10 * (i % 7) + if i % 2 == 0 { 500 } else { 0 }, if i % 2 == 0 { "web" } else { "phone" });
    }
    std::fs::write(data.join("workspace/quotes.csv"), csv).unwrap();
    let normal_days = ((none_days.iter().sum::<f64>() / none_days.len() as f64) * 100.0).round() / 100.0;

    // The model: the weekly look, and each idea's test.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let model_port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let workers = Arc::new(Mutex::new(Vec::<(Instant, String)>::new()));
    let looks = Arc::new(Mutex::new(0usize));
    let retry = Arc::new(AtomicBool::new(false));
    let (s2, w2, l2, r2) = (seen.clone(), workers.clone(), looks.clone(), retry.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (seen, workers, looks, retry) = (s2.clone(), w2.clone(), l2.clone(), r2.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                let body = read_request(&stream);
                seen.lock().unwrap().push(body.clone());
                let reply = if body.contains("growth ideas worth testing") {
                    let mut n = looks.lock().unwrap();
                    *n += 1;
                    if !retry.load(Ordering::SeqCst) {
                        scout_ideas(*n > 1)
                    } else if body.contains(r#"left_out_last_time\":["#) {
                        json!({"ideas": [scout_ideas(false)["ideas"][0].clone()]})
                    } else {
                        json!({"ideas": [scout_ideas(false)["ideas"][1].clone()]}) // the one with the invented figure
                    }
                } else if let Some(at) = body.rfind("Test this idea: ") {
                    let exp: String = body[body.rfind("Growth experiment exp-").unwrap() + 18..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                    let first = !workers.lock().unwrap().iter().any(|(_, e)| *e == exp);
                    workers.lock().unwrap().push((Instant::now(), exp.clone()));
                    std::thread::sleep(Duration::from_millis(200));
                    if first {
                        // The idea's own rows, as the card wrote them: "(rows where col is value and col is value)".
                        let task = &body[at..];
                        let rows = task.split("(rows where ").nth(1).and_then(|r| r.split(')').next()).unwrap_or("");
                        let pick: Vec<Value> = rows.split(" and ").filter_map(|p| p.split_once(" is ")).map(|(c, v)| eq(c, v)).collect();
                        json!({"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp, "where": pick, "verdict": "running", "promote_to_playbook": false}})
                    } else {
                        json!({"done": true, "summary": "Measured."})
                    }
                } else {
                    json!({"done": true, "summary": "ok"})
                };
                let payload = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply.to_string()}, "finish_reason": "stop"}], "usage": {"prompt_tokens": 100, "completion_tokens": 10, "total_tokens": 110}}).to_string();
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
            });
        }
    });
    let cfg = Config { data_dir: data.clone(), workspace_dir: data.join("workspace"), memory_path: data.join("memory.md"), model_base_url: format!("http://127.0.0.1:{model_port}/v1"), model_id: "deepseek-v4.1-flash".into(), api_key: Some("test-key".into()) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    let server_cfg = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, server_cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    let (status, body, cookie) = http(app, "POST", "/api/auth/setup", Some(&json!({"username": "ada", "password": "AdminPassword!123", "display_name": "Ada"}).to_string()), "");
    assert_eq!(status, 201, "{body}");
    let me = serde_json::from_str::<Value>(&body).unwrap()["user"]["person_id"].as_str().unwrap().to_string();
    // The old records come in through the real import.
    let (status, body, _) = http(app, "POST", "/api/import/sources", Some(&json!({"name": "quotes", "kind": "file", "file": "quotes.csv"}).to_string()), &cookie);
    assert_eq!(status, 200, "{body}");

    // Before anything is due the model has not been asked.
    assert_eq!(*looks.lock().unwrap(), 0);
    // The box's own hourly pass takes the first look; nobody asked.
    let (status, body, _) = http(app, "POST", "/api/improve/library/run", Some("{}"), &cookie);
    assert_eq!(status, 200, "{body}");
    let cards = |decisions: &Value, status: &str| -> Vec<Value> { decisions["decisions"].as_array().unwrap().iter().filter(|d| d["kind"] == "growth_idea" && d["status"] == status).cloned().collect() };
    let waiting = cards(&json_of(app, "/api/decisions", &cookie), "pending");
    assert_eq!(waiting.len(), 3, "three ideas, never more: {waiting:#?}");
    assert_eq!(*looks.lock().unwrap(), 1);
    let goals: Vec<&str> = waiting.iter().map(|d| d["title"].as_str().unwrap()).collect();
    assert_eq!(goals, ["Try this? Get quotes paid sooner", "Try this? Win bigger quotes", "Try this? Raise what each quote is worth"], "the idea with an invented figure is left out, the fifth waits for next week");

    // Every figure on a card is worked out from the rows.
    let first = &waiting[0];
    assert_eq!((first["yes"].as_str(), first["no"].as_str()), (Some("Yes, test it"), Some("Not now")));
    let text = first["summary"].as_str().unwrap();
    assert!(text.contains(&format!("Normally the average days to pay in quotes is {normal_days} (40 rows where follow up is none)")), "{text}");
    assert!(text.contains("It spends $0.50 at most") && text.contains("In your records the best way, \"Call after sending\", gets 21.5"), "{text}");
    let steps: Vec<&str> = first["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert_eq!(steps, ["Call after sending: 21.5 over 40 rows where follow up is call", "Text after sending: 32 over 40 rows where follow up is text"]);
    // What the model was shown: figures from the data, and nothing about a person.
    let asked = seen.lock().unwrap()[0].clone();
    assert!(asked.contains("average_of") && asked.contains("days_to_pay") && asked.contains("follow_up") && asked.contains("\\\"rows\\\":120"), "{asked}");
    assert!(!asked.contains("555-0199") && asked.contains("personal, values not shown"), "a personal column's values went to the model");
    assert!(json_of(app, "/api/notifications", &cookie)["notifications"].as_array().unwrap().iter().filter(|n| n["title"].as_str().is_some_and(|t| t.starts_with("Try this?"))).count() == 3, "the phone is told once per card");

    // Never a pile: asking again this week brings nothing and costs no model call.
    let (status, body, _) = http(app, "POST", "/api/growth/ideas/run", Some("{}"), &cookie);
    assert_eq!(status, 200, "{body}");
    let said: Value = serde_json::from_str(&body).unwrap();
    assert!(said["ideas"].as_array().unwrap().is_empty() && said["note"].as_str().unwrap().contains("3 ideas this week already"), "{body}");
    http(app, "POST", "/api/improve/library/run", Some("{}"), &cookie);
    assert_eq!(*looks.lock().unwrap(), 1, "the hourly pass waits a week");

    // Two yeses and a no. The first test starts; the second waits its turn; the no is remembered.
    let id = |d: &Value| d["id"].as_str().unwrap().to_string();
    let answer = |d: &Value, what: &str| -> String {
        let (status, body, _) = http(app, "POST", &format!("/api/decisions/{}/{what}", id(d)), Some("{}"), &cookie);
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).unwrap()["outcome"].as_str().unwrap_or("").to_string()
    };
    let one = answer(&waiting[0], "approve");
    let two = answer(&waiting[1], "approve");
    let no = answer(&waiting[2], "deny");
    assert!(one.contains("comparing these ways in your records now"), "{one}");
    assert!(two.contains("Another idea test is running, so this one starts when it finishes"), "{two}");
    assert!(no.contains("will not suggest this one again"), "{no}");

    let results = || -> Vec<Value> { json_of(app, "/api/decisions", &cookie)["decisions"].as_array().unwrap().iter().filter(|d| matches!(d["kind"].as_str(), Some("growth_winner" | "growth_result")) && d["status"] == "pending").cloned().collect() };
    for _ in 0..300 {
        if results().len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(results().len(), 2, "one result card for each test");
    // Paying sooner is the aim, so a fall in days is a win: the card says so and offers the best way.
    let sooner = results().into_iter().find(|d| d["summary"].as_str().unwrap_or("").contains("Get quotes paid sooner")).unwrap();
    assert_eq!(sooner["kind"], "growth_winner", "{sooner}");
    let text = sooner["summary"].as_str().unwrap();
    assert!(text.contains("best, 48.8% lower"), "{text}");
    let experiments: Value = serde_json::from_str(&std::fs::read_to_string(data.join("company/growth_experiments.json")).unwrap()).unwrap();
    let exps = experiments["experiments"].as_array().unwrap();
    assert_eq!(exps.len(), 4, "the declined idea was never tested: {exps:?}");
    let batch_of = |exp: &str| exps.iter().find(|e| e["id"] == exp).unwrap()["batch_id"].as_str().unwrap().to_string();
    let mut order: Vec<(Instant, String)> = workers.lock().unwrap().iter().map(|(t, e)| (*t, batch_of(e))).collect();
    order.sort();
    let batches: Vec<&String> = order.iter().map(|(_, b)| b).collect();
    let switches = batches.windows(2).filter(|w| w[0] != w[1]).count();
    assert_eq!(switches, 1, "one test finished before the next began: {batches:?}");
    // The starting number is the one Ergon worked out and the card showed.
    let called = exps.iter().find(|e| e["hypothesis"].as_str().unwrap().starts_with("Call after sending")).unwrap();
    assert_eq!(called["metric_before"].as_f64(), Some(normal_days), "{called}");
    assert_eq!(called["metric_after"].as_f64(), Some(21.5), "{called}");
    // The last card is posted a moment before its idea is marked tested.
    let read_saved = || -> Value { serde_json::from_str(&std::fs::read_to_string(data.join("company/growth_ideas.json")).unwrap()).unwrap() };
    for _ in 0..100 {
        if read_saved()["ideas"].as_array().unwrap().iter().all(|i| i["status"] != "started") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let saved = read_saved();
    let status_of = |goal: &str| saved["ideas"].as_array().unwrap().iter().find(|i| i["goal"] == goal).unwrap()["status"].as_str().unwrap().to_string();
    assert_eq!((status_of("Get quotes paid sooner").as_str(), status_of("Win bigger quotes").as_str(), status_of("Raise what each quote is worth").as_str()), ("tested", "tested", "denied"));
    assert!(saved["ideas"].as_array().unwrap().iter().all(|i| i["budget_usd"] == 0.5));

    // A week and a day on: the same idea and the declined one do not come back; a new one does. The model is told what was tried.
    let owner = Owner { id: &me, dir: &data.join("people").join(&me), events: None };
    let later = ergon_rs::records::now_millis() + 8 * 86_400_000;
    let more = look(&cfg, &data, &owner, later, false).unwrap();
    assert_eq!(more.iter().map(|c| c["goal"].as_str().unwrap()).collect::<Vec<_>>(), ["Get website quotes paid sooner"], "{more:#?}");
    let told = seen.lock().unwrap().iter().rev().find(|r| r.contains("already_tried")).unwrap().clone();
    assert!(told.contains("Raise what each quote is worth") && told.contains("denied"), "{told}");
    // Asked again inside the week, Ergon does not look at the same records twice; new records are worth another look.
    let calls = *looks.lock().unwrap();
    let said = look(&cfg, &data, &owner, later + 10, true).unwrap_err();
    assert!(said.contains("already looked at these records this week"), "{said}");
    assert_eq!(*looks.lock().unwrap(), calls);
    std::fs::write(data.join("workspace/orders.csv"), format!("order,amount\n{}", (1..=30).map(|n| format!("O{n},{}\n", 100 + n)).collect::<String>())).unwrap();
    let (status, body, _) = http(app, "POST", "/api/import/sources", Some(&json!({"name": "orders", "kind": "file", "file": "orders.csv"}).to_string()), &cookie);
    assert_eq!(status, 200, "{body}");
    assert!(look(&cfg, &data, &owner, later + 20, true).unwrap().is_empty());
    assert_eq!(*looks.lock().unwrap(), calls + 1, "new records, new look");
    // Two months on, tried ideas may be suggested again; one turned down never is.
    let back = look(&cfg, &data, &owner, later + 70 * 86_400_000, false).unwrap();
    assert!(!back.is_empty() && back.iter().all(|c| c["goal"] != "Raise what each quote is worth"), "{back:#?}");
    // When no idea holds up the model is told why and tries once more (here: on a fresh person's Today).
    retry.store(true, Ordering::SeqCst);
    let calls = *looks.lock().unwrap();
    let fresh = root.join("fresh-owner");
    std::fs::create_dir_all(&fresh).unwrap();
    let again = look(&cfg, &data, &Owner { id: &me, dir: &fresh, events: None }, later + 140 * 86_400_000, false).unwrap();
    assert_eq!(again.iter().map(|c| c["goal"].as_str().unwrap()).collect::<Vec<_>>(), ["Get quotes paid sooner"], "{again:#?}");
    assert_eq!(*looks.lock().unwrap(), calls + 2, "an answer nothing of which held up, then one try with the reasons");
    let told = seen.lock().unwrap().iter().rev().find(|r| r.contains(r#"left_out_last_time\":["#)).unwrap().clone();
    assert!(told.contains("not in the numbers"), "{told}");
    let _ = std::fs::remove_dir_all(&root);
}
