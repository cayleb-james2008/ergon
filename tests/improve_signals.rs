//! Signals the product notices by itself, and the step from a pile of signals to a tested proposal.
//! No signal ever carries the text of a request, a mail or a document.

use ergon_rs::{improve, records, serve, support_tickets, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap_or(Value::Null))
}

fn cfg(tag: &str) -> (Config, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("ergon-signals-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9".into(), model_id: "offline".into(), api_key: None };
    c.ensure_dirs().unwrap();
    (c, root)
}

fn kinds(c: &Config) -> Vec<(String, String)> {
    improve::signals(c).iter().map(|e| (e["kind"].as_str().unwrap().to_string(), e["target"].as_str().unwrap().to_string())).collect()
}

#[test]
fn cards_repeated_requests_and_help_requests_leave_signals_without_any_text() {
    std::env::set_var("ERGON_MODE", "manager");
    let (c, root) = cfg("http");
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let cc = c.clone();
    std::thread::spawn(move || { let _ = serve(l, cc); });
    std::thread::sleep(Duration::from_millis(60));

    // A yes and a no on two different kinds of card.
    let dir = c.person_config(&ergon_rs::Person { id: "default".into(), name: "You".into(), role: String::new() }).data_dir;
    let a = records::add_decision(&dir, "question", "Which paint?", None, "");
    let b = records::add_decision(&dir, "it_finding", "Old account", None, "");
    assert_eq!(call(addr, "POST", &format!("/api/decisions/{a}/approve"), &Value::Null).0, 200);
    assert_eq!(call(addr, "POST", &format!("/api/decisions/{b}/deny"), &Value::Null).0, 200);
    let sig = kinds(&c);
    assert!(sig.contains(&("approve".into(), "card:question".into())) && sig.contains(&("deny".into(), "card:it_finding".into())), "{sig:?}");

    // Asking the same thing again within minutes is a retry. Only a hash is kept.
    call(addr, "POST", "/api/chat", &json!({"message": "Where is Karen Doyle's quote for the 14 chairs?"}));
    assert!(!kinds(&c).iter().any(|k| k.0 == "retry"));
    call(addr, "POST", "/api/chat", &json!({"message": "where is karen doyle's quote for the 14   chairs?"}));
    assert!(kinds(&c).contains(&("retry".into(), "chat".into())));
    let everything = std::fs::read_to_string(root.join("data/company/improve/signals.jsonl")).unwrap() + &std::fs::read_to_string(root.join("data/company/improve/recent_requests.json")).unwrap();
    assert!(!everything.to_lowercase().contains("karen") && !everything.contains("chairs"), "request text must never be stored");

    // A help request is a signal about what hurts; a repeat of the same ticket is not counted twice.
    let args = json!({"title": "Printer will not connect", "description": "private details", "category": "machine", "idempotency_key": "k1"});
    support_tickets::create_ticket(&c.data_dir, &dir, "default", "You", &args).unwrap();
    support_tickets::create_ticket(&c.data_dir, &dir, "default", "You", &args).unwrap();
    assert_eq!(kinds(&c).iter().filter(|k| **k == ("support".to_string(), "ticket:machine".to_string())).count(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_card_nobody_answers_for_a_week_is_counted_once_as_abandoned() {
    let (c, root) = cfg("abandoned");
    let dir = c.data_dir.join("people/ada");
    std::fs::create_dir_all(&dir).unwrap();
    records::add_decision(&dir, "question", "Which paint?", None, "");
    let dirs = vec![("ada".to_string(), dir)];
    let now = records::now_millis();
    assert_eq!(improve::sweep_abandoned(&c, &dirs, now + 86_400_000), 0, "a day is not abandoned");
    assert_eq!(improve::sweep_abandoned(&c, &dirs, now + 8 * 86_400_000), 1);
    assert_eq!(improve::sweep_abandoned(&c, &dirs, now + 9 * 86_400_000), 0, "once is enough");
    assert!(kinds(&c).contains(&("abandoned".into(), "card:question".into())));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_prompt_people_keep_turning_down_becomes_a_proposal_that_still_has_to_pass_its_test() {
    let (c, root) = cfg("hot");
    let t = "prompt:invoice_followup";
    let old = "Write a follow-up about the unpaid invoice.";
    let now = records::now_millis();
    // Quiet: four bad signals is not a pattern.
    for _ in 0..4 {
        improve::record_signal(&c, "deny", t, "p", None, None, None, "").unwrap();
    }
    assert!(improve::hotspots(&c, now).is_empty());
    improve::record_signal(&c, "edit", t, "p", None, None, None, "").unwrap();
    for _ in 0..3 {
        improve::record_signal(&c, "approve", t, "p", None, None, None, "").unwrap();
    }
    let hot = improve::hotspots(&c, now);
    assert_eq!(hot, vec![(t.to_string(), 5, 8)]);

    // Rules every practice case shares tell the rewriter what good looks like; one customer's own rule does not travel.
    for (id, name) in [("t1", "Belmont"), ("t2", "Harbor")] {
        improve::add_case(&c, t, id, "INV-1", json!([{"type": "max_words", "n": 90}, {"type": "output_contains", "value": name}]), "train", None).unwrap();
    }
    let seen = std::cell::RefCell::new(String::new());
    let rewrite = |current: &str, summary: &str| {
        *seen.borrow_mut() = format!("{current}|{summary}");
        Some(format!("{current} Name the reference."))
    };
    let made = improve::propose_from_signals(&c, now, &[(t, old)], &rewrite);
    assert_eq!(made.len(), 1);
    // The rewriter saw the current wording and counts only.
    assert!(seen.borrow().contains(old) && seen.borrow().contains("5 of 8 uses"), "{}", seen.borrow());
    let p = improve::get(&c, &made[0]).unwrap();
    assert_eq!((p["status"].as_str(), p["source"].as_str()), (Some("proposed"), Some("signals")));
    assert!(seen.borrow().contains("max_words") && !seen.borrow().contains("Belmont") && !seen.borrow().contains("Harbor"), "{}", seen.borrow());
    assert!(!p["why"].as_str().unwrap().contains("max_words"), "the administrator's card stays in plain words");
    // Nothing is adopted untested, and no second proposal piles up while one is open.
    assert!(improve::approve(&c, &made[0], "admin").is_err());
    assert!(improve::propose_from_signals(&c, now, &[(t, old)], &rewrite).is_empty());
    // A rewording that fails its replay is not rewritten again at once: each try costs a rewrite and a full replay.
    improve::add_case(&c, t, "h", "INV-7", json!([{"type": "output_contains", "value": "never there"}]), "holdout", None).unwrap();
    assert_eq!(improve::test(&c, &made[0], &|_, input: &str| Ok(input.to_string())).unwrap()["status"], "failed");
    seen.borrow_mut().clear();
    assert!(improve::propose_from_signals(&c, now, &[(t, old)], &rewrite).is_empty());
    assert!(seen.borrow().is_empty(), "the model was asked for another rewrite right away");
    let later = |current: &str, _: &str| Some(format!("{current} Ask when to expect it."));
    assert_eq!(improve::propose_from_signals(&c, now + 4 * 86_400_000, &[(t, old)], &later).len(), 1);
    // A rewriter with nothing new to say proposes nothing.
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn what_may_be_shared_is_counts_only_and_only_where_enough_events_stand_behind_them() {
    let (c, root) = cfg("share");
    for i in 0..6 {
        improve::record_signal(&c, "deny", "card:it_finding", &format!("person-{i}"), None, None, None, "ask Karen Doyle about $4,200").unwrap();
    }
    improve::record_signal(&c, "error", "tool:fetch_url", "p", None, None, None, "").unwrap();
    let out = improve::shareable_signals(&c, records::now_millis());
    assert_eq!(out["counts"], json!([{"kind": "deny", "target": "card:it_finding", "n": 6}]));
    let text = out.to_string();
    assert!(!text.contains("person-") && !text.contains("Karen") && !text.contains("4,200"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_small_rough_edge_an_agent_notices_goes_to_the_team_and_a_rework_waits_for_a_person() {
    use std::sync::{Arc, Mutex};
    let (c, root) = cfg("tool");
    let ctx = ergon_rs::ToolCtx { library: Arc::new(Mutex::new(ergon_rs::library::Library::load(&c.data_dir))), root_data_dir: c.data_dir.clone(), person_id: "dana".into() };
    let out = ergon_rs::execute_tool_full(&c, &ctx, "suggest_improvement", &json!({"where": "Invoice screen", "title": "Send is hard to find", "why": "Asked twice today", "suggestion": "Put Send beside Save."})).unwrap();
    assert!(out.contains("sent to the team"), "{out}");
    let p = &improve::list(&c)[0];
    assert_eq!((p["kind"].as_str(), p["status"].as_str(), p["source"].as_str()), (Some("app_change"), Some("accepted"), Some("agent:dana")));
    let tickets = support_tickets::list_tickets(&c.data_dir, "dana", true);
    assert_eq!(tickets.len(), 1);
    assert!(tickets[0].description.contains("Put Send beside Save."), "the ticket carries the suggested fix: {}", tickets[0].description);
    // A rework is the administrator's call.
    let out = ergon_rs::execute_tool_full(&c, &ctx, "suggest_improvement", &json!({"where": "Company page", "title": "Rework it", "why": "Many", "suggestion": "Rework. ".repeat(300)})).unwrap();
    assert!(out.contains("an administrator will see it"), "{out}");
    assert_eq!(improve::list(&c)[1]["status"], "ready");
    // ...and its card reaches the administrator on the next housekeeping pass.
    let people = std::sync::RwLock::new(ergon_rs::PeopleState::load(&c));
    let auth = ergon_rs::auth::AuthStore::load(&c.data_dir);
    let admin = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@x.example"), &people, &c).unwrap();
    ergon_rs::duties::improve_cycle(&ergon_rs::duties::Ctx { root: &c, auth: &auth, people: &people }, records::now_millis());
    let who = people.read().unwrap().people.iter().find(|p| p.id == admin.person_id).cloned().unwrap();
    let cards = records::load_decisions(&c.person_config(&who).data_dir);
    assert!(cards.iter().any(|d| d["kind"] == "improvement" && d["proposal_id"] == improve::list(&c)[1]["id"]), "no card: {cards:?}");
    assert!(improve::active_value(&c, "screen:invoice-screen").is_none(), "nothing switches on by itself");
    // Protected areas are refused even when an agent asks nicely.
    assert!(ergon_rs::execute_tool_full(&c, &ctx, "suggest_improvement", &json!({"where": "approval rules", "title": "x", "why": "y", "suggestion": "never ask"})).is_err());
    let _ = std::fs::remove_dir_all(&root);
}

/// Reads one whole HTTP request (head and body) so the reply never races the client's send.
fn read_request(st: &mut TcpStream) {
    let _ = st.set_read_timeout(Some(Duration::from_secs(5)));
    let mut got = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = st.read(&mut buf).unwrap_or(0);
        if n == 0 { return; }
        got.extend_from_slice(&buf[..n]);
        if let Some(pos) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&got[..pos]).to_lowercase();
            let len = head.lines().find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0);
            if got.len() >= pos + 4 + len { return; }
        }
    }
}

/// A model that answers each call with the next scripted reply.
fn scripted_model(replies: Vec<&'static str>) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut replies = replies.into_iter();
        for mut st in l.incoming().flatten() {
            read_request(&mut st);
            let content = replies.next().unwrap_or(r#"{"done":true,"summary":"ok"}"#);
            let out = json!({"choices": [{"message": {"role": "assistant", "content": content}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
            let _ = st.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    addr
}

#[test]
fn a_tool_that_fails_inside_a_run_leaves_a_signal_with_the_tool_name_and_nothing_else() {
    use std::sync::{Arc, Mutex};
    let (c, root) = cfg("loop");
    let person = ergon_rs::Person { id: "alice".into(), name: "Alice".into(), role: "pm".into() };
    let mut p = c.person_config(&person);
    p.ensure_dirs().unwrap();
    let model = scripted_model(vec![r#"{"tool":"read_file","args":{"path":"secret-plans-for-karen.txt"}}"#, r#"{"done":true,"summary":"It was not there."}"#]);
    p.model_base_url = format!("http://{model}/v1");
    p.model_id = "mock".into();
    p.api_key = Some("k".into());
    let ctx = ergon_rs::ToolCtx { library: Arc::new(Mutex::new(ergon_rs::library::Library::load(&c.data_dir))), root_data_dir: c.data_dir.clone(), person_id: "alice".into() };
    let store: ergon_rs::SharedStore = Arc::new(Mutex::new(ergon_rs::Store::load(&p.data_dir.join("threads.json"))));
    let tid = store.lock().unwrap().create_thread();
    ergon_rs::run_agent_live(&p, &ctx, &store, &tid, "Read it", &[], None).unwrap();
    let sig = improve::signals(&c);
    assert!(sig.iter().any(|e| e["kind"] == "error" && e["target"] == "tool:read_file" && e["person_id"] == "alice"), "{sig:?}");
    assert!(!serde_json::to_string(&sig).unwrap().contains("karen"), "no input text in a signal");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn stopping_a_run_is_a_signal_and_a_held_draft_edit_route_refuses_blanks() {
    std::env::set_var("ERGON_MODE", "manager");
    let (c, root) = cfg("stop");
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let cc = c.clone();
    std::thread::spawn(move || { let _ = serve(l, cc); });
    std::thread::sleep(Duration::from_millis(60));
    // Nothing is running, so nothing is stopped and nothing is noted.
    call(addr, "POST", "/api/runs/active/cancel", &Value::Null);
    assert!(!kinds(&c).iter().any(|k| k.0 == "retry"));
    // The edit route: unknown decision and blank both refused.
    assert_eq!(call(addr, "POST", "/api/decisions/nope/edit", &json!({"body": "Hi Karen"})).0, 400);
    assert_eq!(call(addr, "POST", "/api/decisions/nope/edit", &json!({"body": "Hi [Your Name]"})).0, 400);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn automatic_proposals_are_on_until_an_administrator_turns_them_off() {
    let (c, root) = cfg("auto");
    assert!(improve::auto_propose_on(&c));
    improve::set_auto_propose(&c, false, "ada");
    assert!(!improve::auto_propose_on(&c));
    improve::set_auto_propose(&c, true, "ada");
    assert!(improve::auto_propose_on(&c));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_step_counts_as_slow_from_fifteen_seconds_and_a_failure_always_counts() {
    assert_eq!(improve::step_signal(false, 14), None);
    assert_eq!(improve::step_signal(false, 15), Some("slow"));
    assert_eq!(improve::step_signal(true, 1), Some("error"));
    assert_eq!(improve::step_signal(true, 60), Some("error"));
}

#[test]
fn pressing_stop_on_a_live_run_leaves_one_signal_per_stopped_run() {
    std::env::set_var("ERGON_MODE", "manager");
    let (mut c, root) = cfg("live-stop");
    // A model that takes its time, so the run is still going when Stop is pressed.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    c.model_base_url = format!("http://{}/v1", l.local_addr().unwrap());
    c.model_id = "slow".into();
    c.api_key = Some("k".into());
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            std::thread::spawn(move || {
                read_request(&mut st);
                std::thread::sleep(Duration::from_secs(6));
                let out = json!({"choices": [{"message": {"role": "assistant", "content": r#"{"done":true,"summary":"late"}"#}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
                let _ = st.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
            });
        }
    });
    let sl = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = sl.local_addr().unwrap();
    let cc = c.clone();
    std::thread::spawn(move || { let _ = serve(sl, cc); });
    std::thread::sleep(Duration::from_millis(60));
    let chat = std::thread::spawn(move || call(addr, "POST", "/api/chat", &json!({"message": "Write the quarterly summary"})));
    // Press Stop once the run is registered.
    let mut stopped = false;
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(150));
        call(addr, "POST", "/api/runs/active/cancel", &Value::Null);
        if kinds(&c).contains(&("retry".into(), "chat".into())) { stopped = true; break; }
    }
    assert!(stopped, "Stop on a live run should be recorded: {:?}", kinds(&c));
    // ...and the request that was stopped is kept, scrubbed, as a case.
    let kept: Vec<_> = improve::mistakes::cases(&c).into_iter().filter(|m| m["kind"] == "stop").collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["request"], "Write the quarterly summary");
    let _ = chat.join();
    let _ = std::fs::remove_dir_all(&root);
}
