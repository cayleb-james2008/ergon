//! A learned tool can post to a web app's own route: the first send waits for the yes button, nothing leaves before it.

use ergon_rs::{tools, Config};
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A local server that answers its requests with `replies` in turn (the last one from then on) and keeps what it was sent.
fn stand_in(replies: Vec<String>) -> (std::net::SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let mut raw = Vec::new();
            // Read the head and the whole body: a model request is bigger than one read.
            while let Ok(n) = st.read(&mut buf) {
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw);
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    body.len() >= head.lines().find_map(|h| h.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok())).unwrap_or(0)
                });
                if n == 0 || done {
                    break;
                }
            }
            let mut got = g.lock().unwrap();
            let reply = &replies[got.len().min(replies.len() - 1)];
            got.push(String::from_utf8_lossy(&raw).to_string());
            drop(got);
            let _ = write!(st, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (addr, got)
}

/// One model answer in the service's shape.
fn answer(content: &str) -> String {
    json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}]}).to_string()
}

#[test]
fn a_web_apps_route_gets_the_row_only_after_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    let root = std::env::temp_dir().join(format!("ergon-route-{}", std::process::id()));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let (app, got) = stand_in(vec!["ok".to_string()]);
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let args = json!({"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": 3}, "_thread": "t1"});
    let offer = ergon_rs::records::add_decision_with(&cfg.data_dir, "tool_offer", "Would this help? New tool: x", None, "t1", json!({"tool_name": "x"}));
    let err = tools::execute_tool(&cfg, "invoke_connector", &args).unwrap_err();
    assert!(err.contains("waits for your person's yes"), "{err}");
    let _ = ergon_rs::records::resolve_decision(&cfg, &offer, false);
    let out = tools::execute_tool(&cfg, "invoke_connector", &args).unwrap();
    assert!(out.contains("parked for your person's approval"), "{out}");
    let id = out.split("decision ").nth(1).unwrap().split(')').next().unwrap().to_string();
    let card = ergon_rs::records::load_decisions(&cfg.data_dir).into_iter().find(|d| d["id"] == id.as_str()).unwrap();
    let said = card["summary"].as_str().unwrap();
    assert!(said.contains("po PO-7") && said.contains("qty 3"), "the card names the row: {said}");
    // the same row queued again, even with the number written as text, is the same card and the same connector
    let again = json!({"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": "3"}, "_thread": "t1"});
    let again = tools::execute_tool(&cfg, "invoke_connector", &again).unwrap();
    assert!(again.starts_with("already parked") && again.contains(&id), "one card per row: {again}");
    let text = json!({"url": format!("http://{app}/api/receive"), "payload": "{\"po\": \"PO-7\", \"qty\": 3}", "_thread": "t1"});
    let text = tools::execute_tool(&cfg, "invoke_connector", &text).unwrap();
    assert!(text.starts_with("already parked"), "the row sent as text is the same card: {text}");
    let store: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(cfg.data_dir.join("connectors.json")).unwrap()).unwrap();
    assert_eq!(store["outbound"].as_array().unwrap().len(), 1, "one route, one connector");
    // naming the route's connector does not get round a tool card still waiting
    let offer = ergon_rs::records::add_decision_with(&cfg.data_dir, "tool_offer", "Would this help? New tool: y", None, "t1", json!({"tool_name": "y"}));
    let by_id = json!({"connector_id": store["outbound"][0]["id"], "payload": {"po": "PO-9", "qty": 1}, "_thread": "t1"});
    let by_id_out = tools::execute_tool(&cfg, "invoke_connector", &by_id);
    assert!(by_id_out.as_ref().is_err_and(|e| e.contains("waits for your person's yes")), "{by_id_out:?}");
    let _ = ergon_rs::records::resolve_decision(&cfg, &offer, false);
    // a payload that is not fields (DeepSeek once sent `true`) never becomes a card
    let junk = tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/receive"), "payload": "true", "_thread": "t1"}));
    assert!(junk.as_ref().is_err_and(|e| e.contains("fields")), "{junk:?}");
    let empty = tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/receive"), "rows": [], "_thread": "t1"}));
    assert!(empty.as_ref().is_err_and(|e| e.contains("fields")), "a send with no fields never becomes a card: {empty:?}");
    // the address written in the id field, or a made-up id beside the address, is still the same route and the same card
    for slip in [json!({"connector_id": format!("http://{app}/api/receive")}), json!({"connector_id": "unused", "url": format!("http://{app}/api/receive")})] {
        let mut args = slip.clone();
        args["payload"] = json!({"po": "PO-7", "qty": 3});
        args["_thread"] = json!("t1");
        let out = tools::execute_tool(&cfg, "invoke_connector", &args);
        assert!(out.as_ref().is_ok_and(|o| o.starts_with("already parked")), "{slip}: {out:?}");
    }
    // a different address never goes out through the first one's connector
    tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/warehouse/inbound/receiving/entries/new?dock=2"), "payload": {"po": "PO-8"}, "_thread": "t1"})).unwrap();
    let held = std::fs::read_to_string(cfg.data_dir.join("decisions.json")).unwrap();
    assert!(held.contains("/entries/new?dock=2"), "held for the address asked for: {held}");
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(got.lock().unwrap().is_empty(), "nothing leaves before Approve");

    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "POST /api/decisions/{id}/approve HTTP/1.1\r\nHost: {addr}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    assert!(resp.contains(" 200 "), "{resp}");
    let sent = got.lock().unwrap().join("\n");
    assert!(sent.starts_with("POST /api/receive") && sent.contains("PO-7"), "{sent}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Their own words ("send", "log ... web app") clear other asked-for connector sends, never a route send.
#[test]
fn a_route_send_they_asked_for_in_their_own_words_still_waits_for_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-route-asked-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (app, got) = stand_in(vec!["ok".to_string()]);
    let call = json!({"tool": "invoke_connector", "args": {"url": format!("http://{app}/api/receive"), "payload": {"po": "PO-7", "qty": 3}}}).to_string();
    let (model, _) = stand_in(vec![answer(&call)]);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "t".into(), api_key: Some("test-key".into()) };
    cfg.ensure_dirs().unwrap();
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let body = json!({"message": "Please log this delivery in our receiving web app and send it", "thread_id": "main"}).to_string();
    let mut s = std::net::TcpStream::connect(addr).unwrap();
    write!(s, "POST /api/chat HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    assert!(got.lock().unwrap().is_empty(), "sent without Approve: {:?}", got.lock().unwrap());
    assert!(std::fs::read_to_string(cfg.data_dir.join("decisions.json")).unwrap_or_default().contains("connector_delivery"), "held as a decision: {resp}");
    let _ = std::fs::remove_dir_all(&root);
}

/// A delivery of several rows is one answer from the model, not one per row; every row still waits for its own Approve.
/// While the new tool waits for its yes, the first refusal ends the batch.
#[test]
fn several_rows_go_in_one_answer_and_each_waits_for_its_own_approve() {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    for (offer_waiting, cards, refusals) in [(false, 3, 0), (true, 0, 1)] {
        let root = std::env::temp_dir().join(format!("ergon-route-rows-{}-{offer_waiting}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (app, got) = stand_in(vec!["ok".to_string()]);
        let send = |po: &str| json!({"tool": "invoke_connector", "args": {"url": format!("http://{app}/api/receive"), "payload": {"po": po, "qty": 3}}});
        let batch = json!({"calls": [send("PO-1"), send("PO-2"), send("PO-3")]}).to_string();
        let (model, asked) = stand_in(vec![answer(&batch), answer(&json!({"done": true, "summary": "They wait on Approve."}).to_string())]);
        let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "t".into(), api_key: Some("test-key".into()) };
        cfg.ensure_dirs().unwrap();
        if offer_waiting {
            ergon_rs::records::add_decision_with(&cfg.data_dir, "tool_offer", "Would this help? New tool: x", None, "main", json!({"tool_name": "x"}));
        }
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = srv.local_addr().unwrap();
        let c = cfg.clone();
        std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
        std::thread::sleep(std::time::Duration::from_millis(80));

        let body = json!({"message": "Please log this delivery in our receiving web app", "thread_id": "main"}).to_string();
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "POST /api/chat HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let held = ergon_rs::records::load_decisions(&cfg.data_dir).iter().filter(|d| d["kind"] == "connector_delivery" && d["status"] == "pending").count();
        assert_eq!(held, cards, "{resp}");
        assert!(got.lock().unwrap().is_empty(), "nothing leaves before Approve");
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "one answer for the whole batch, one to finish");
        assert_eq!(asked[1].matches("Not yet: the new tool").count(), refusals);
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Models batch more than file reads. Nothing in a batch turns into an "unknown tool" answer.
#[test]
fn a_batch_of_other_calls_runs_without_asking_the_model_again() {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    // every call in one answer runs, in order
    for (batch, ran) in [(["browse_library", "list_plugins"], 2), (["update_memory", "update_memory"], 2)] {
        let root = std::env::temp_dir().join(format!("ergon-batch-{}-{ran}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let calls = json!({"calls": batch.map(|t| json!({"tool": t, "args": {"query": "x", "content": "- likes tea"}}))}).to_string();
        let (model, asked) = stand_in(vec![answer(&calls), answer(&json!({"done": true, "summary": "Looked."}).to_string())]);
        let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "t".into(), api_key: Some("test-key".into()) };
        cfg.ensure_dirs().unwrap();
        let srv = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = srv.local_addr().unwrap();
        let c = cfg.clone();
        std::thread::spawn(move || { let _ = ergon_rs::serve(srv, c); });
        std::thread::sleep(std::time::Duration::from_millis(80));

        let body = json!({"message": "What can you already do for receiving?", "thread_id": "main"}).to_string();
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "POST /api/chat HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "{resp}");
        assert!(!asked[1].contains("unknown tool"), "{}", asked[1]);
        let threads = std::fs::read_to_string(cfg.data_dir.join("threads.json")).unwrap();
        assert_eq!(batch.iter().collect::<std::collections::HashSet<_>>().iter().map(|t| threads.matches(&format!("Tool: {t}")).count()).sum::<usize>(), ran, "{threads}");
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Acting in an app waits for the tool's yes in code; looking does not.
#[test]
fn clicks_and_typing_in_an_app_wait_for_the_tool_but_looking_does_not() {
    use ergon_rs::{library, tools::ToolCtx};
    use std::sync::{Arc, Mutex};
    let root = std::env::temp_dir().join(format!("ergon-click-gate-{}", std::process::id()));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&cfg.data_dir))), root_data_dir: cfg.data_dir.clone(), person_id: "default".into() };
    ergon_rs::records::add_decision_with(&cfg.data_dir, "tool_offer", "Would this help? New tool: x", None, "t1", json!({"tool_name": "x"}));
    for action in ["click", "type_text", "press"] {
        let err = tools::execute_tool_full(&cfg, &ctx, "desktop_action", &json!({"action": action, "window": "1", "element": "e1", "text": "x", "key": "tab", "_thread": "t1"})).unwrap_err();
        assert!(err.contains("waits for your person's yes"), "{action}: {err}");
    }
    // Reading the window is not held back (it fails here only because no computer is paired).
    let look = tools::execute_tool_full(&cfg, &ctx, "desktop_action", &json!({"action": "read_window", "window": "1", "_thread": "t1"}));
    assert!(look.is_err_and(|e| !e.contains("waits for your person's yes")));
    let _ = std::fs::remove_dir_all(&root);
}
