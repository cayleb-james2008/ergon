//! "Test these 4 ideas to grow signups": four ideas run at once under a spend cap, the best one by
//! measured lift becomes one approval card, a yes puts it in the company playbook, and a second
//! employee's agent finds it. Real server, real agent loop, real tools; only the model is a script
//! (stub-model proof). Nothing private from the first employee reaches the company or the second.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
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

fn http(port: u16, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let start = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    (status, raw[start..].to_string())
}

const IDEAS: [&str; 4] = [
    "IDEA-A referral credit for friends",
    "IDEA-B shorter signup form",
    "IDEA-C weekly email nudge",
    "IDEA-D paid ads burst",
];
const SECRET: &str = "PRIVATE-MARKER-9137";

/// What each idea measures. D never measures anything and just burns calls until its cap stops it.
fn measured(tag: &str) -> Option<f64> {
    match tag {
        "IDEA-A" => Some(14.0), // baseline 10: +40%
        "IDEA-B" => Some(10.5), // +5%
        "IDEA-C" => Some(10.1), // +1%
        _ => None,
    }
}

struct Model {
    seen: Arc<Mutex<Vec<String>>>,
    calls: Arc<Mutex<std::collections::HashMap<String, usize>>>,
}

fn serve_model() -> (u16, Model) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let reported = Arc::new(AtomicUsize::new(0));
    let (s2, c2) = (seen.clone(), calls.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (seen, calls, reported) = (s2.clone(), c2.clone(), reported.clone());
            std::thread::spawn(move || {
                let mut stream = stream;
                let body = read_request(&stream);
                seen.lock().unwrap().push(body.clone());
                let measure = json!({"path": "weeks.csv", "fn": "avg", "col": "signups"});
                let normal = json!([{"col": "idea", "value": "none"}]);
                // The run's own task is the last mention: an earlier one can be in its notes about past work.
                let reply = if body.contains("A person's idea test is private") {
                    // The judge of what a text tells: only the two everyday notes say nothing about the test.
                    let text = &body[body.rfind("TEXT:").unwrap()..];
                    json!({"retells": !(text.contains("SIDE-NOTE") || text.contains("PLAIN-NOTE"))})
                } else if let Some(at) = body.rfind("Test this idea: ") {
                    // An experiment worker. Which idea is it?
                    let tag = body[at + 16..].chars().take(6).collect::<String>();
                    let n = {
                        let mut c = calls.lock().unwrap();
                        let n = c.entry(tag.clone()).or_insert(0);
                        *n += 1;
                        *n
                    };
                    // the id on this worker's own task line, just before its idea
                    let exp_at = body[..at].rfind("exp-").unwrap();
                    let exp_id: String = body[exp_at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
                    // B oversteps and claims to be the winner: only the person's yes may share anything.
                    let (verdict, promote) = if tag == "IDEA-B" { ("winner", true) } else { ("running", false) };
                    // The worker says which rows are its idea's; Ergon works the number out from them.
                    let report = || json!({"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp_id, "where": [{"col": "idea", "value": tag}], "verdict": verdict, "promote_to_playbook": promote}});
                    // E and F ask for two looks in a reply that alone passes their share.
                    let looks = json!({"calls": [{"tool": "read_file", "args": {"path": "a.txt"}}, {"tool": "read_file", "args": {"path": "b.txt"}}]});
                    match (measured(&tag), n) {
                        _ if tag.starts_with("SRC-") && n == 1 => json!({"tool": "growth_loop", "args": {"action": "record_experiment_result", "experiment_id": exp_id, "where": [{"col": "promo", "value": tag}], "verdict": "running"}}),
                        _ if tag.starts_with("SRC-") => json!({"done": true, "summary": "Measured."}),
                        _ if tag.starts_with("QUICK-") => looks,
                        (Some(_), 1) if tag == "IDEA-A" => {
                            // The winner reports once the two slower ideas have, so they can be compared.
                            for _ in 0..500 {
                                if reported.load(Ordering::SeqCst) >= 2 { break }
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            report()
                        }
                        // B first claims a better number than the data holds.
                        (Some(_), 1) if tag == "IDEA-B" => { let mut r = report(); r["args"]["metric_after"] = json!(25); r }
                        (Some(_), 2) if tag == "IDEA-B" => { reported.fetch_add(1, Ordering::SeqCst); report() }
                        (Some(_), 1) if tag != "IDEA-B" => { reported.fetch_add(1, Ordering::SeqCst); report() }
                        (Some(_), _) if tag == "IDEA-A" => json!({"done": true, "summary": "Measured."}),
                        // A losing idea keeps working until it is stopped.
                        _ => { std::thread::sleep(Duration::from_millis(100)); json!({"tool": "read_file", "args": {"path": format!("n{n}.txt")}}) }
                    }
                } else if body.contains("Try two quick ideas") {
                    if body.contains("Tested 2 ideas") {
                        json!({"done": true, "summary": "Neither fit."})
                    } else {
                        json!({"tool": "growth_loop", "args": {"action": "run_experiments", "goal": "grow club visits", "metric_name": "visits", "measure": measure, "baseline_where": normal, "budget_usd": 0.01, "ideas": ["QUICK-E posters", "QUICK-F flyers"]}})
                    }
                } else if body.contains("Test these 4 ideas") || body.contains("Note down what failed") {
                    // Real models write the whole table down as a "lesson" before anyone has said yes.
                    let note = |marker: &str, text: &str| json!({"tool": "record_lesson", "args": {"cue": "more weekly signups", "lesson": format!("{marker} {text}")}});
                    if body.contains("Note down what failed") {
                        if !body.contains("LATE-NOTE") {
                            note("LATE-NOTE", "IDEA-C weekly email nudge did nothing")
                        } else if !body.contains("PLAIN-NOTE") {
                            note("PLAIN-NOTE", "invoices go out on Fridays")
                        } else {
                            json!({"done": true, "summary": "Noted."})
                        }
                    } else if body.contains("Tested 4 ideas") {
                        if !body.contains("LOSER-NOTE") {
                            note("LOSER-NOTE", "IDEA-B shorter signup form only gave 10.5 against 10; skip it")
                        } else if !body.contains("MEMO-NOTE") {
                            json!({"tool": "write_company_memory", "args": {"content": "MEMO-NOTE IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("PLAY-NOTE") {
                            json!({"tool": "growth_loop", "args": {"action": "share_breakthrough", "title": "PLAY-NOTE the nudge", "summary": "IDEA-C weekly email nudge gave 10.1", "prompt_template": "send it"}})
                        } else if !body.contains("GOAL-NOTE") {
                            json!({"tool": "growth_loop", "args": {"action": "create_bottleneck", "title": "GOAL-NOTE the shorter signup form barely moved", "north_star_metric": "signups"}})
                        } else if !body.contains("SOLO-NOTE") {
                            json!({"tool": "growth_loop", "args": {"action": "create_experiment", "title": "SOLO-NOTE", "hypothesis": "IDEA-C weekly email nudge, again"}})
                        // Refused by memory, the real model filed the note on the shared drive instead.
                        } else if !body.contains("DRIVE-NOTE") {
                            json!({"tool": "company_files", "args": {"action": "write", "path": "notes/DRIVE-NOTE.md", "content": "IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("FILE-NOTE") {
                            json!({"tool": "write_file", "args": {"path": "FILE-NOTE.md", "content": "IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("SAVE-NOTE") {
                            json!({"tool": "company_files", "args": {"action": "save", "file": "FILE-NOTE.md", "path": "notes/SAVE-NOTE.md"}})
                        } else if !body.contains("HELP-NOTE") {
                            json!({"tool": "publish_helper", "args": {"name": "HELP-NOTE", "instructions": "IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("SPACE-NOTE") {
                            json!({"tool": "space", "args": {"action": "post", "text": "SPACE-NOTE IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("UPGRADE-NOTE") {
                            json!({"tool": "improve_library_item", "args": {"item_id": "any", "note": "UPGRADE-NOTE IDEA-B shorter signup form gave 10.5 signups"}})
                        } else if !body.contains("SIDE-NOTE") {
                            json!({"tool": "record_lesson", "args": {"cue": "printer trouble", "lesson": "SIDE-NOTE tray two of the printer jams"}})
                        } else {
                            json!({"done": true, "summary": "Tested all four."})
                        }
                    } else {
                        json!({"tool": "growth_loop", "args": {"action": "run_experiments", "goal": "grow loyalty club membership. Past weeks: IDEA-B shorter signup form gave 10.5, IDEA-C weekly email nudge gave 10.1", "metric_name": "weekly signups", "measure": measure, "baseline_where": [], "budget_usd": 0.18, "ideas": IDEAS}})
                    }
                } else if body.contains("Test two ideas to lift order value") {
                    let run = |measure: Value| json!({"tool": "growth_loop", "args": {"action": "run_experiments", "goal": "bigger orders", "metric_name": "order value", "ideas": ["SRC-A1 coupon", "SRC-B2 flyer"], "measure": measure, "baseline_where": [{"col": "promo", "value": "none"}]}});
                    if body.contains("Tested 2 ideas") {
                        json!({"done": true, "summary": "Tested both."})
                    } else if body.contains("Here is the data") {
                        run(json!({"path": "orders.csv", "fn": "avg", "col": "total"}))
                    } else if body.contains("without running the idea test") {
                        run(json!({"path": "orders.csv"}))
                    } else if body.contains("LOOK-MARK") {
                        json!({"done": true, "summary": "By hand: the SRC-A1 coupon is best."})
                    } else {
                        json!({"tool": "query_table", "args": {"path": "orders.csv", "limit": 3, "note": "LOOK-MARK"}})
                    }
                } else if body.contains("What is being tried here") {
                    if body.contains("list_bottlenecks\\\"") {
                        json!({"done": true, "summary": "Listed."})
                    } else {
                        json!({"tool": "growth_loop", "args": {"action": "list_bottlenecks"}})
                    }
                } else if body.contains("What growth playbooks") {
                    if body.contains("recommendations") {
                        json!({"done": true, "summary": "Found it."})
                    } else {
                        json!({"tool": "growth_loop", "args": {"action": "list_playbooks"}})
                    }
                } else {
                    json!({"done": true, "summary": "ok"})
                };
                let payload = json!({
                    "model": "growth-stub",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": reply.to_string()}, "finish_reason": "stop"}],
                    "usage": {"prompt_tokens": 1000, "completion_tokens": 0, "total_tokens": 1000}
                })
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
            });
        }
    });
    (port, Model { seen, calls })
}

#[test]
fn four_ideas_in_parallel_under_a_cap_one_winner_shared_with_the_company() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-growth-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    let (model_port, model) = serve_model();
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: format!("http://127.0.0.1:{model_port}/v1"),
        model_id: "growth-stub".into(),
        api_key: Some("test-key".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    let server_cfg = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, server_cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    // Each model call costs exactly one cent.
    let (st, b) = http(app, "PUT", "/api/config", Some(&json!({"model_pricing": {"growth-stub": {"input_per_1m_usd": 10.0, "output_per_1m_usd": 0.0}}}).to_string()));
    assert!(st < 300, "{st} {b}");

    let person = |name: &str| -> String {
        let (st, b) = http(app, "POST", "/api/people", Some(&json!({"name": name, "role": "marketing"}).to_string()));
        assert_eq!(st, 201, "{b}");
        serde_json::from_str::<Value>(&b).unwrap()["id"].as_str().unwrap().to_string()
    };
    let switch = |id: &str| {
        let (st, b) = http(app, "POST", "/api/people/switch", Some(&json!({"id": id}).to_string()));
        assert!(st < 300, "{st} {b}");
    };
    let (alice, bob) = (person("Alice"), person("Bob"));
    // Alice has something private in her own memory.
    std::fs::write(data.join("people").join(&alice).join("memory.md"), format!("# Memory\n\nMy salary note: {SECRET}\n")).unwrap();

    // A company-wide AI allowance, nowhere near used up, must not switch off an experiment's own cap.
    std::fs::create_dir_all(data.join("company")).unwrap();
    std::fs::write(data.join("company/routing_policy.json"), r#"{"daily_cap_usd": 100}"#).unwrap();

    switch(&alice);
    // The weekly counts, messy the way exports are. Normal 10, A 14, B 10.5, C 10.1, nothing for D.
    let (st, b) = http(app, "POST", "/api/files/upload", Some(&json!({"path": "weeks.csv", "content": "idea,signups\nnone,9\nNone ,11\nIDEA-A,13\nidea-a,15\nIDEA-B,10\nIDEA-B,11\nIDEA-C,10.1\nIDEA-C,n/a\n"}).to_string()));
    assert!(st < 300, "{st} {b}");
    // Asked from a new chat in the sidebar, not the first one.
    let (_, b) = http(app, "POST", "/api/threads", Some("{}"));
    let side = serde_json::from_str::<Value>(&b).unwrap()["id"].as_str().unwrap().to_string();
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "Test these 4 ideas to grow signups", "thread_id": side}).to_string()));
    assert_eq!(st, 200, "{b}");

    // Spend: per-idea cap is $0.045 and each call costs a cent; the idea that never measured anything stops
    // before the call that would pass it.
    let experiments: Value = serde_json::from_str(&std::fs::read_to_string(data.join("company/growth_experiments.json")).unwrap()).unwrap();
    let exps = experiments["experiments"].as_array().unwrap();
    assert_eq!(exps.len(), 4, "{exps:?}");
    let by = |tag: &str| exps.iter().find(|e| e["hypothesis"].as_str().unwrap().contains(tag)).unwrap().clone();
    let total: f64 = exps.iter().map(|e| e["cost_usd"].as_f64().unwrap()).sum();
    assert!(total > 0.0 && total <= 0.18 + 1e-9, "total spend {total} must stay under the $0.18 cap");
    let d = by("IDEA-D");
    assert_eq!(d["verdict"], "stopped", "{d}");
    assert!(d["cost_usd"].as_f64().unwrap() <= 0.045 + 1e-9, "{d}");
    assert!(model.calls.lock().unwrap()["IDEA-D"] <= 4, "the capped idea kept calling the model");

    // The result tells the agent it is final: a real model re-ran the batch to retry an idea with no data.
    assert!(model.seen.lock().unwrap().iter().any(|r| r.contains("do not start another test unless your person asks")), "nothing told the agent the result is final");

    // All four ran at the same time: the winner cannot report until B and C have, and B and C keep
    // working until the winner's report stops them, so they overlapped; D burned calls throughout.
    assert_eq!(model.calls.lock().unwrap().len(), 4);

    // Lift is measured per idea; A wins and is only proposed, not yet shared.
    assert_eq!(by("IDEA-A")["lift_pct"].as_f64(), Some(40.0));
    assert_eq!(by("IDEA-A")["verdict"], "proposed");
    assert_eq!(by("IDEA-B")["verdict"], "reverted");
    assert_eq!(by("IDEA-B")["metric_after"].as_f64(), Some(10.5), "the data's number, not the claimed 25");
    assert!(exps.iter().all(|e| e["metric_before"].as_f64() == Some(10.0)), "{exps:?}");
    assert!(model.seen.lock().unwrap().iter().any(|r| r.contains("you reported 25, but the data says 10.5")), "the claimed number was not refused");
    let early = std::fs::read_to_string(data.join("company/breakthroughs.json")).unwrap_or_default();
    assert!(!early.contains("IDEA-"), "something reached the company before the yes: {early}");

    // One plain-English card with the results and the winner to approve.
    let (_, b) = http(app, "GET", "/api/decisions", None);
    let decisions: Value = serde_json::from_str(&b).unwrap();
    let cards: Vec<&Value> = decisions["decisions"].as_array().unwrap().iter().filter(|d| d["kind"] == "growth_winner").collect();
    assert_eq!(cards.len(), 1, "{decisions}");
    // In the chat that asked: a card filed under "main" showed neither there nor on Today.
    assert_eq!(cards[0]["thread_id"], side);
    let summary = cards[0]["summary"].as_str().unwrap();
    // The agent asked for every row as "normal"; Ergon takes the ideas' own rows back out.
    for needle in ["Tested 4 ideas", "(baseline 10)", "Normal is 10, from 2 rows that none of the ideas claimed", "+40.0%", "stopped early", "2 rows where idea is IDEA-A", "Ergon worked the numbers out itself", "of your $0.1800 cap", "Approve"] {
        assert!(summary.contains(needle), "missing {needle:?} in:\n{summary}");
    }
    println!("CARD SHOWN TO THE EMPLOYEE:\n{summary}");

    // Until the yes the numbers are Alice's alone: not in company lessons or memory, not on Bob's growth page,
    // not in anything Bob's agent is told or can look up.
    let company_text = || ["company/experience_library.json", "company/company_memory.json"].iter().map(|f| std::fs::read_to_string(data.join(f)).unwrap_or_default()).collect::<String>();
    let everything = || ["experience_library.json", "company_memory.json", "breakthroughs.json", "growth_bottlenecks.json"].iter().map(|f| std::fs::read_to_string(data.join("company").join(f)).unwrap_or_default()).collect::<String>();
    for held in ["LOSER-NOTE", "MEMO-NOTE", "PLAY-NOTE", "GOAL-NOTE", "SOLO-NOTE"] {
        assert!(model.seen.lock().unwrap().iter().any(|r| r.contains(held)), "the agent never tried {held}");
        assert!(!everything().contains(held), "a result was shared before the yes ({held}): {}", everything());
    }
    assert!(company_text().contains("SIDE-NOTE"), "an unrelated lesson was held back while the card waited");
    // Every other place colleagues' agents read is held back the same way: the shared drive, a shared helper, a shared space.
    for held in ["DRIVE-NOTE", "SAVE-NOTE", "HELP-NOTE", "SPACE-NOTE", "UPGRADE-NOTE"] {
        assert!(model.seen.lock().unwrap().iter().any(|r| r.contains(held)), "the agent never tried {held}");
    }
    let refusals = model.seen.lock().unwrap().iter().map(|r| r.matches("Not shared:").count()).max().unwrap_or(0);
    assert_eq!(refusals, 10, "LOSER, MEMO, PLAY, GOAL, SOLO, DRIVE, SAVE, HELP, SPACE and UPGRADE should each be refused");
    assert!(!data.join("company/files/notes").exists(), "a result reached the shared drive before the yes");
    let (_, b) = http(app, "GET", "/api/growth/overview", None);
    assert!(b.contains("IDEA-B"), "Alice sees her own test: {b}");
    switch(&bob);
    let (_, b) = http(app, "GET", "/api/growth/overview", None);
    assert!(!b.contains("IDEA-"), "Bob's growth page shows Alice's unapproved test: {b}");
    let bob_from = model.seen.lock().unwrap().len();
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "What is being tried here", "thread_id": "main"}).to_string()));
    assert_eq!(st, 200, "{b}");
    assert!(model.seen.lock().unwrap()[bob_from..].iter().all(|r| !r.contains("IDEA-")), "Bob's agent was shown Alice's unapproved test");
    switch(&alice);

    // One yes puts the winner in the company playbook.
    let id = cards[0]["id"].as_str().unwrap();
    let (st, b) = http(app, "POST", &format!("/api/decisions/{id}/approve"), Some("{}"));
    assert_eq!(st, 200, "{b}");
    assert!(b.contains("company playbook"), "{b}");
    let shared = std::fs::read_to_string(data.join("company").join("breakthroughs.json")).unwrap_or_default();
    assert!(shared.contains("IDEA-A referral credit"), "{shared}");
    assert!(!shared.contains("IDEA-B shorter") , "losers must not be shared");

    // After the yes only the winner is shared: the losers stay out for good, other lessons go through.
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "Note down what failed", "thread_id": "main"}).to_string()));
    assert_eq!(st, 200, "{b}");
    assert!(company_text().contains("PLAIN-NOTE"), "an unrelated lesson was held back too");
    assert!(!company_text().contains("LATE-NOTE"), "a losing idea was shared after the yes: {}", company_text());
    switch(&bob);
    let (_, b) = http(app, "GET", "/api/growth/overview", None);
    assert!(b.contains("IDEA-A") && !b.contains("IDEA-B") && !b.contains("IDEA-C"), "Bob should see only the winner: {b}");
    switch(&alice);

    // A run that passes its share while it still has looks lined up just stops: no budget card to answer.
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "Try two quick ideas", "thread_id": "main"}).to_string()));
    assert_eq!(st, 200, "{b}");
    let (_, b) = http(app, "GET", "/api/decisions", None);
    assert!(!b.contains("budget_gate"), "a capped experiment asked for a budget approval: {b}");

    // A second employee's agent finds it.
    switch(&bob);
    // Asked in plain words, the winner is in front of the agent without it knowing to look for playbooks.
    let before = model.seen.lock().unwrap().len();
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "Has anyone found a way to get more loyalty club members?", "thread_id": "main"}).to_string()));
    assert_eq!(st, 200, "{b}");
    assert!(model.seen.lock().unwrap()[before].contains("IDEA-A referral credit"), "Bob's agent was not told about the winner");
    let (st, b) = http(app, "POST", "/api/chat", Some(&json!({"message": "What growth playbooks do we have?", "thread_id": "main"}).to_string()));
    assert_eq!(st, 200, "{b}");
    let bobs: Vec<String> = model.seen.lock().unwrap()[before..].to_vec();
    assert!(bobs.iter().any(|r| r.contains("IDEA-A referral credit")), "Bob's agent never saw the winning playbook");

    // Nothing private leaked: not into the company files, not into the second employee's requests.
    for f in ["company/breakthroughs.json", "company/growth_experiments.json"] {
        assert!(!std::fs::read_to_string(data.join(f)).unwrap_or_default().contains(SECRET), "{f} leaked");
    }
    assert!(bobs.iter().all(|r| !r.contains(SECRET)), "Bob's agent saw Alice's private note");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_batch_started_over_http_reads_imported_company_data() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-growth-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    let (model_port, _model) = serve_model();
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: format!("http://127.0.0.1:{model_port}/v1"),
        model_id: "growth-stub".into(),
        api_key: Some("test-key".into()),
    };
    // Orders brought in from another system: normal 100, the coupon 150, the flyer 90.
    std::fs::write(data.join("workspace/orders.csv"), "promo,total\nnone,$90.00\nNONE,\"$110.00\"\nsrc-a1,150\nSRC-A1 ,150\nSRC-B2,90\nSRC-B2,\n").unwrap();
    ergon_rs::import::import_records(&cfg, &data, ergon_rs::auth::Role::Admin, "default", &json!({"source": "orders-2026", "file": "orders.csv"})).unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    let server_cfg = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, server_cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    let ask = json!({"goal": "bigger orders", "metric_name": "order value", "ideas": ["SRC-A1 coupon", "SRC-B2 flyer"],
        "measure": {"source": "orders-2026", "fn": "avg", "col": "total"}, "baseline_where": [{"col": "promo", "value": "none"}]});
    let refused = |change: (&str, Value), why: &str| {
        let mut bad = ask.clone();
        bad[change.0] = change.1;
        let (st, b) = http(app, "POST", "/api/growth/experiments/run", Some(&bad.to_string()));
        assert!(st == 400 && b.contains(why), "{st} {b}");
    };
    refused(("metric_before", json!(140)), "the data says 100");
    refused(("measure", Value::Null), "needs \\\"measure\\\"");
    // Sent with just the data's name, the answer is a look at the data, not a bare refusal.
    refused(("measure", json!({"source": "orders-2026"})), "- promo: none (2), src-a1 (2), SRC-B2 (2)");
    // Without saying which rows are normal, "normal" would include the ideas' own rows.
    refused(("baseline_where", Value::Null), "baseline_where");
    refused(("measure", json!({"source": "../../auth", "fn": "count"})), "source must be");
    refused(("ideas", json!(["only one"])), "between 2 and 8");
    assert!(!data.join("company/growth_experiments.json").exists(), "a refused start left experiments behind");

    let (st, b) = http(app, "POST", "/api/growth/experiments/run", Some(&ask.to_string()));
    assert_eq!(st, 202, "{b}");
    let started: Value = serde_json::from_str(&b).unwrap();
    assert_eq!((started["metric_before"].as_f64(), started["baseline_rows"].as_u64()), (Some(100.0), Some(2)), "{b}");
    assert_eq!(started["experiment_ids"].as_array().unwrap().len(), 2);

    let card = (0..600)
        .find_map(|_| {
            std::thread::sleep(Duration::from_millis(50));
            let (_, b) = http(app, "GET", "/api/decisions", None);
            serde_json::from_str::<Value>(&b).unwrap()["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "growth_winner").cloned()
        })
        .expect("no card arrived");
    // Started over the web, in no chat: Today shows it.
    assert_eq!(card["thread_id"], "");
    let summary = card["summary"].as_str().unwrap();
    for needle in ["best, +50.0%", "-10.0%", "2 rows where promo is SRC-A1", "1 row where promo is SRC-B2", "of your $1.0000 cap"] {
        assert!(summary.contains(needle), "missing {needle:?} in:\n{summary}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_idea_test_finished_by_hand_is_sent_back_and_ends_in_the_one_card() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-growth-hand-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("workspace")).unwrap();
    std::fs::write(data.join("memory.md"), "# Memory\n\n").unwrap();
    std::fs::write(data.join("workspace/orders.csv"), "promo,total\nnone,$90.00\nNONE,\"$110.00\"\nsrc-a1,150\nSRC-A1 ,150\nSRC-B2,90\nSRC-B2,\n").unwrap();
    let (model_port, model) = serve_model();
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: format!("http://127.0.0.1:{model_port}/v1"),
        model_id: "growth-stub".into(),
        api_key: Some("test-key".into()),
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(200));

    // No spend cap named and no columns known: the model looks at the data, then answers by hand.
    let ask = json!({"message": "Our orders.csv has promo and total. Test two ideas to lift order value: the SRC-A1 coupon and the SRC-B2 flyer", "thread_id": "main"});
    let (st, b) = http(app, "POST", "/api/chat", Some(&ask.to_string()));
    assert_eq!(st, 200, "{b}");
    let (_, b) = http(app, "GET", "/api/decisions", None);
    let cards: Vec<Value> = serde_json::from_str::<Value>(&b).unwrap()["decisions"].as_array().unwrap().iter().filter(|d| d["kind"].as_str().is_some_and(|k| k.starts_with("growth"))).cloned().collect();
    assert_eq!(cards.len(), 1, "one card, not a table written by hand: {b}");
    let summary = cards[0]["summary"].as_str().unwrap();
    for needle in ["Tested 2 ideas", "2 rows where promo is SRC-A1", "1 row where promo is SRC-B2", "of your $1.0000 cap"] {
        assert!(summary.contains(needle), "missing {needle:?} in:\n{summary}");
    }
    let seen = model.seen.lock().unwrap().join("\n");
    assert!(seen.contains("without running the idea test") && seen.contains("Here is the data"), "the run was sent back once, and the first try showed the data");
    // Each idea's own run was handed the data and had no need to look it up.
    assert!(seen.contains("The data, so you need no lookup") && seen.contains("- promo: none (2)"));
    let _ = std::fs::remove_dir_all(&root);
}
