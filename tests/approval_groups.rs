//! Rows for one web app are shown and answered together, and nothing else is: the real server, the real decision routes, a
//! stand-in web app that records what actually arrives and a stand-in model that queues the calls.

use ergon_rs::connectors::upsert_outbound_connector;
use ergon_rs::{records, tools, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

/// A local server that answers its requests with `replies` in turn (the last one from then on) and keeps what it was sent.
fn stand_in(replies: Vec<String>) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for mut st in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let mut raw = Vec::new();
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

fn answer(content: &str) -> String {
    json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": content}, "finish_reason": "stop"}]}).to_string()
}

fn http(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(60))).unwrap();
    let body = body.to_string();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    (head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), serde_json::from_str(rest).unwrap_or(Value::Null))
}

fn company(name: &str, model: String) -> (Config, SocketAddr) {
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let root = std::env::temp_dir().join(format!("ergon-groups-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("ws"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "t".into(), api_key: Some("test-key".into()) };
    cfg.ensure_dirs().unwrap();
    let srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = srv.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(srv, c);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));
    (cfg, addr)
}

fn pending(cfg: &Config) -> Vec<Value> {
    records::load_decisions(&cfg.data_dir).into_iter().filter(|d| d["status"] == "pending").collect()
}

/// A run that queues five rows and one that reads as money, beside an email and a delete already waiting: only the five plain rows share a card, and a yes to
/// them touches nothing else.
#[test]
fn five_rows_share_one_card_and_everything_else_keeps_its_own() {
    let (app, got) = stand_in(vec!["ok".to_string()]);
    let route = format!("http://{app}/api/receive");
    let row = |po: &str, qty: u32| json!({"tool": "invoke_connector", "args": {"url": route, "payload": {"po": po, "qty": qty}}});
    let money = json!({"tool": "invoke_connector", "args": {"url": route, "payload": {"po": "PO-9", "price": 12}}});
    let batch = json!({"calls": [row("PO-1", 3), row("PO-2", 1), row("PO-3", 8), money, row("PO-4", 2), row("PO-5", 5)]}).to_string();
    let (model, _) = stand_in(vec![answer(&batch), answer(&json!({"done": true, "summary": "Waiting on your yes."}).to_string())]);
    let (cfg, addr) = company("run", model.to_string());
    let policy = ergon_rs::load_workspace_policy(&cfg.data_dir);
    upsert_outbound_connector(&cfg.data_dir, &json!({"id": "work-mail", "name": "Work mail", "kind": "smtp_relay", "require_approval": true, "smtp_config": {
        "host": "127.0.0.1", "port": 9, "security": "plain_loopback_test", "username_secret_key": "u", "password_secret_key": "p", "from_addr": "me@demo.example"},
        "secrets": {"u": "demo", "p": "demo-pass"}}), &policy).unwrap();
    let erase = records::add_decision(&cfg.data_dir, "delete", "Delete old.txt", Some("old.txt"), "main");
    tools::execute_tool(&cfg, "invoke_connector", &json!({"connector_id": "work-mail", "payload": {"to": "pat@demo.example", "subject": "Delivery", "body": "It arrived."}, "_thread": "main"})).unwrap();

    let (code, chat) = http(addr, "POST", "/api/chat", &json!({"message": "Please log this delivery in our receiving web app", "thread_id": "main"}));
    assert_eq!(code, 200, "{chat}");
    assert!(got.lock().unwrap().is_empty(), "nothing leaves before a yes");

    // What Today and the phone read: one group of five rows, and three cards that stand alone.
    let (_, brief) = http(addr, "GET", "/api/brief", &Value::Null);
    let asks = brief["pending_decisions"].as_array().unwrap();
    let grouped: Vec<&Value> = asks.iter().filter(|d| d["group"].is_string()).collect();
    assert_eq!(grouped.len(), 5, "{brief}");
    assert!(grouped.iter().all(|d| d["group"] == grouped[0]["group"] && d["summary"].as_str().unwrap().starts_with("Send to ")), "{grouped:?}");
    let alone: Vec<&Value> = asks.iter().filter(|d| d["group"].is_null()).collect();
    assert_eq!(alone.len(), 3, "the money row, the email and the delete each keep their own card: {alone:?}");
    assert!(alone.iter().any(|d| d["summary"].as_str().unwrap().contains("price 12")));
    assert!(alone.iter().any(|d| d["summary"].as_str().unwrap().starts_with("Send the email")));
    assert!(alone.iter().any(|d| d["id"] == erase.as_str()));

    // The same five in the chat, as cards that carry the group and say what each row holds.
    let cards: Vec<Value> = grouped.iter().map(|d| ergon_rs::ui_cards::get_card(&cfg.data_dir, &format!("perm-{}", d["id"].as_str().unwrap())).expect("a card in the chat").card.to_json()).collect();
    assert!(cards.iter().all(|c| c["group"] == grouped[0]["group"] && c["summary"].as_str().unwrap().contains(", qty ")), "{cards:?}");
    let money_id = alone.iter().find(|d| d["summary"].as_str().unwrap().contains("price 12")).unwrap()["id"].as_str().unwrap();
    let card = ergon_rs::ui_cards::get_card(&cfg.data_dir, &format!("perm-{money_id}")).expect("a card in the chat").card.to_json();
    assert_eq!(card["group"], "", "{card}");

    // One tap on the group is five yeses through the same route a single card uses, in order. The rest still waits.
    for d in &grouped {
        assert_eq!(http(addr, "POST", &format!("/api/decisions/{}/approve", d["id"].as_str().unwrap()), &json!({})).0, 200);
    }
    let sent = got.lock().unwrap().join("\n");
    let order: Vec<usize> = ["PO-1", "PO-2", "PO-3", "PO-4", "PO-5"].iter().map(|po| sent.find(po).unwrap_or_else(|| panic!("{po} never arrived: {sent}"))).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "in the order they were queued: {sent}");
    assert_eq!(sent.matches("POST /api/receive").count(), 5, "each row exactly once: {sent}");
    assert!(!sent.contains("PO-9"), "the money row waits for its own yes");
    assert_eq!(pending(&cfg).len(), 3, "the yes to a group answers only the group");
    let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
}

/// Rows answered together are one yes, five separate sittings earn one offer, and the offer's yes lets only plain rows for that one
/// route go in without asking. Everything the group rule keeps apart still asks.
#[test]
fn five_sittings_earn_one_offer_and_only_plain_rows_for_that_route_stop_asking() {
    let (app, got) = stand_in(vec!["ok".to_string()]);
    let (cfg, addr) = company("trust", "127.0.0.1:9".to_string());
    let route = format!("http://{app}/api/receive");
    let queue = |po: &str, extra: Value| {
        let mut payload = json!({"po": po, "qty": 3});
        payload.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        tools::execute_tool(&cfg, "invoke_connector", &json!({"url": route, "payload": payload, "_thread": "t1"})).unwrap()
    };
    let held = |out: &str| out.starts_with("parked").then(|| out.split("decision ").nth(1).unwrap().split(')').next().unwrap().to_string());
    let answer_one = |id: &str, verb: &str| assert_eq!(http(addr, "POST", &format!("/api/decisions/{id}/{verb}"), &json!({})).0, 200);
    let rule = || serde_json::from_str::<Value>(&std::fs::read_to_string(cfg.data_dir.join("trust.json")).unwrap_or_default()).unwrap_or(Value::Null);
    let offers = || pending(&cfg).into_iter().filter(|d| d["kind"] == "trust_offer").collect::<Vec<_>>();
    // Ten minutes later, as far as the count can tell.
    let later = || {
        let mut t = rule();
        for r in t["rules"].as_object_mut().unwrap().values_mut() {
            r["at"] = json!(0);
        }
        std::fs::write(cfg.data_dir.join("trust.json"), t.to_string()).unwrap();
    };
    let sitting = |n: usize| {
        let ids: Vec<String> = (0..2).map(|i| held(&queue(&format!("PO-{n}{i}"), json!({}))).expect("held")).collect();
        ids.iter().for_each(|id| answer_one(id, "approve"));
    };

    sitting(1);
    let key = rule()["rules"].as_object().unwrap().keys().next().unwrap().clone();
    assert_eq!(rule()["rules"][&key]["yes"], 1, "two rows answered together are one yes");
    for n in 2..5 {
        later();
        sitting(n);
    }
    assert!(offers().is_empty(), "four sittings are not five");
    later();
    sitting(5);
    assert_eq!(offers().len(), 1, "five sittings ask once");
    assert!(offers()[0]["summary"].as_str().unwrap().contains("rows for"), "{:?}", offers()[0]);
    later();
    sitting(6);
    assert_eq!(offers().len(), 1, "and only once");
    answer_one(offers()[0]["id"].as_str().unwrap(), "approve");

    // Now a plain row for that route goes in on its own, and is listed.
    let before = got.lock().unwrap().len();
    let out = queue("PO-70", json!({}));
    assert!(out.starts_with("delivered"), "{out}");
    assert_eq!(got.lock().unwrap().len(), before + 1);
    let (_, list) = http(addr, "GET", "/api/trust", &Value::Null);
    assert!(list["rules"][0]["to"].as_str().unwrap().starts_with("Rows for "), "{list}");
    assert!(list["sent"][0]["summary"].as_str().unwrap().contains("PO-70"), "{list}");

    // What still asks: money, a person's address, another address, a strict workspace, and anything after a no.
    assert!(held(&queue("PO-71", json!({"price": 4}))).is_some(), "money");
    assert!(held(&queue("PO-72", json!({"contact": "pat@demo.example"}))).is_some(), "an address");
    let other = tools::execute_tool(&cfg, "invoke_connector", &json!({"url": format!("http://{app}/api/other"), "payload": {"po": "PO-73"}, "_thread": "t1"})).unwrap();
    assert!(held(&other).is_some(), "another route");
    ergon_rs::save_workspace_policy(&cfg.data_dir, "strict_client").unwrap();
    assert!(held(&queue("PO-74", json!({}))).is_some(), "a strict workspace always asks");
    ergon_rs::save_workspace_policy(&cfg.data_dir, "fast_internal").unwrap();
    let no = held(&queue("PO-75", json!({"price": 4}))).unwrap();
    assert!(queue("PO-76", json!({})).starts_with("delivered"), "still on");
    answer_one(&no, "deny");
    assert!(held(&queue("PO-77", json!({}))).is_some(), "a no on a row for that app starts over");
    assert!(!got.lock().unwrap().join("\n").contains("PO-71"), "nothing that asked went out");
    let _ = std::fs::remove_dir_all(cfg.data_dir.parent().unwrap());
}
