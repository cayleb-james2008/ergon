//! Approvals that shrink as trust builds, with the real server, the real decision routes and a
//! stand-in mail server that counts what actually arrives.

use ergon_rs::connectors::{invoke_connector_for_agent, upsert_outbound_connector, InvokeOutcome};
use ergon_rs::{records, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

fn mail_server() -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got = Arc::new(AtomicUsize::new(0));
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut w = st.try_clone().unwrap();
            let mut r = BufReader::new(st);
            let _ = w.write_all(b"220 stand-in\r\n");
            let mut line = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let up = line.to_ascii_uppercase();
                let reply: &[u8] = if up.starts_with("EHLO") {
                    b"250-stand-in\r\n250 AUTH PLAIN LOGIN\r\n"
                } else if up.starts_with("AUTH") {
                    b"235 ok\r\n"
                } else if up.starts_with("DATA") {
                    let _ = w.write_all(b"354 go\r\n");
                    loop {
                        line.clear();
                        if r.read_line(&mut line).unwrap_or(0) == 0 || line == ".\r\n" {
                            break;
                        }
                    }
                    g.fetch_add(1, Ordering::SeqCst);
                    b"250 queued\r\n"
                } else if up.starts_with("QUIT") {
                    let _ = w.write_all(b"221 bye\r\n");
                    break;
                } else {
                    b"250 ok\r\n"
                };
                let _ = w.write_all(reply);
            }
        }
    });
    (addr, got)
}

fn http(port: u16, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(30))).unwrap();
    let body = body.to_string();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    (head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), serde_json::from_str(rest).unwrap_or(Value::Null))
}

#[test]
fn five_yeses_earn_one_offer_and_only_plain_mail_to_that_person_stops_asking() {
    std::env::set_var("ERGON_MAIL_SEND", "on"); // the only mail server here is the stand-in below
    let root = std::env::temp_dir().join(format!("ergon-trust-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("data/workspace"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "offline".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let _policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let (smtp, delivered) = mail_server();
    let policy = ergon_rs::load_workspace_policy(&cfg.data_dir);
    let (c, _) = upsert_outbound_connector(&cfg.data_dir, &json!({"name": "Work mail", "kind": "smtp_relay", "require_approval": true, "smtp_config": {
        "host": "127.0.0.1", "port": smtp.port(), "security": "plain_loopback_test", "username_secret_key": "u", "password_secret_key": "p", "from_addr": "me@demo.example"},
        "secrets": {"u": "demo", "p": "demo-pass"}}), &policy).unwrap();
    let connector = c["id"].as_str().unwrap().to_string();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let served = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(l, served, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));

    // Some(card id) when it was held for a yes, None when it went straight out.
    let send = |to: Value, body: &str| match invoke_connector_for_agent(&cfg, &connector, &json!({"to": to, "subject": "Delivery", "body": body}), None, "").unwrap() {
        InvokeOutcome::Held { decision_id, .. } => Some(decision_id),
        InvokeOutcome::Delivered(_) => None,
    };
    let pat = || json!("pat@demo.example");
    let answer = |id: &str, yes: &str| assert_eq!(http(port, "POST", &format!("/api/decisions/{id}/{yes}"), &json!({})).0, 200);
    let offers = || records::load_decisions(&cfg.data_dir).into_iter().filter(|d| d["kind"] == "trust_offer" && d["status"] == "pending").collect::<Vec<_>>();
    let yes_times = |n: usize| (0..n).for_each(|_| answer(&send(pat(), "See you Friday.").expect("held"), "approve"));

    // An edit and a no each start the count over.
    yes_times(4);
    let edited = send(pat(), "See you Friday.").unwrap();
    assert_eq!(http(port, "POST", &format!("/api/decisions/{edited}/edit"), &json!({"body": "See you Monday."})).0, 200);
    answer(&edited, "approve");
    yes_times(4);
    answer(&send(pat(), "See you Friday.").unwrap(), "deny");
    yes_times(4);
    assert!(offers().is_empty(), "no offer until five in a row");
    yes_times(1);
    assert_eq!(offers().len(), 1);
    yes_times(2);
    assert_eq!(offers().len(), 1, "offered once");
    answer(offers_id(&offers()), "approve");

    let before = delivered.load(Ordering::SeqCst);
    assert_eq!(send(pat(), "Running ten minutes late."), None, "now it goes without asking");
    assert_eq!(delivered.load(Ordering::SeqCst), before + 1);
    let (_, list) = http(port, "GET", "/api/trust", &Value::Null);
    assert_eq!(list["rules"][0]["to"], "pat@demo.example", "{list}");
    assert!(list["sent"][0]["summary"].as_str().unwrap().contains("pat@demo.example"), "{list}");

    // Everything else still asks.
    assert!(send(json!("sam@demo.example"), "Running late.").is_some(), "a new recipient");
    assert!(send(pat(), "Your invoice is attached.").is_some(), "money");
    assert!(send(pat(), "That is $40.").is_some(), "money");
    assert!(send(json!(["pat@demo.example", "sam@demo.example"]), "Hi.").is_some(), "more than one person");
    assert!(send(json!("pat@demo.example, sam@demo.example"), "Hi.").is_some(), "more than one person");
    std::fs::write(cfg.workspace_dir.join("a.txt"), "x").unwrap();
    let with_file = invoke_connector_for_agent(&cfg, &connector, &json!({"to": "pat@demo.example", "body": "Hi.", "attachments": ["a.txt"]}), None, "").unwrap();
    assert!(matches!(with_file, InvokeOutcome::Held { .. }), "a file");

    // The administrator's switch stops it, and so does one tap.
    assert_eq!(http(port, "POST", "/api/trust/switch", &json!({})).0, 400);
    for body in ["Send 500 today.", "Please pay\nme.", "My account changed."] {
        assert_eq!(ergon_rs::trust::key("c", &json!({"to": "pat@demo.example", "body": body}), false), None, "{body}");
    }
    assert_eq!(ergon_rs::trust::key("c", &json!({"to": "pat@demo.example", "_note": "x"}), false), None);
    assert_eq!(http(port, "POST", "/api/trust/switch", &json!({"enabled": false})).0, 200);
    assert!(send(pat(), "Hello.").is_some());
    assert_eq!(http(port, "POST", "/api/trust/switch", &json!({"enabled": true})).0, 200);
    assert_eq!(send(pat(), "Hello."), None);
    let key = list["rules"][0]["key"].clone();
    assert_eq!(http(port, "POST", "/api/trust/revoke", &json!({"key": key})).0, 200);
    assert!(send(pat(), "Hello.").is_some(), "revoked");

    // A no after the rule is on turns it off: here on a money card, which could never have counted.
    yes_times(5);
    answer(offers_id(&offers()), "approve");
    assert_eq!(send(pat(), "Hello."), None);
    answer(&send(pat(), "Please send payment.").unwrap(), "deny");
    assert!(send(pat(), "Hello.").is_some(), "a no starts over");

    // Ten a day, then it asks again; a strict workspace always asks.
    yes_times(5);
    answer(offers_id(&offers()), "approve");
    let went = (0..12).filter(|_| send(pat(), "Hello.").is_none()).count();
    assert!(went <= 10 && went > 0, "{went}");
    for d in records::load_decisions(&cfg.data_dir).iter().filter(|d| d["status"] == "pending") {
        records::expire_decision(&cfg.data_dir, d["id"].as_str().unwrap(), "test");
    }
    ergon_rs::trust::forget(&cfg.data_dir, key.as_str().unwrap());
    yes_times(5);
    answer(offers_id(&offers()), "approve");
    std::fs::remove_file(cfg.data_dir.join("trust.json")).unwrap();
    std::fs::write(cfg.data_dir.join("trust.json"), json!({"rules": {key.as_str().unwrap(): {"on": true}}, "sent": []}).to_string()).unwrap();
    assert_eq!(send(pat(), "Hello."), None);
    ergon_rs::save_workspace_policy(&cfg.data_dir, "strict_client").unwrap();
    assert!(send(pat(), "Hello.").is_some(), "strict workspaces always ask");
    ergon_rs::save_workspace_policy(&cfg.data_dir, "fast_internal").unwrap();

    // A delete card never counts toward anything.
    for i in 0..6 {
        let id = records::add_decision(&cfg.data_dir, "delete", "Delete x", Some(&format!("gone-{i}")), "");
        answer(&id, "approve");
    }
    assert!(offers().is_empty());
}

fn offers_id(o: &[Value]) -> &str {
    o[0]["id"].as_str().unwrap()
}

#[test]
fn only_an_administrator_can_switch_it_for_the_company() {
    use ergon_rs::auth::{route_access, RouteAccess};
    assert_eq!(route_access("POST", "/api/trust/switch"), RouteAccess::RequireAdmin);
}

/// The way a connected Microsoft account sends: the same rule applies to those cards.
#[test]
fn a_connected_outlook_account_earns_the_same_trust() {
    let root = std::env::temp_dir().join(format!("ergon-trust-ms-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("data/workspace"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    std::env::set_var("ERGON_MAIL_SEND", "on");
    let _policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let graph = l.local_addr().unwrap();
    let sent = Arc::new(AtomicUsize::new(0));
    let n = sent.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let (mut line, mut len) = (String::new(), 0usize);
            let mut first = String::new();
            loop {
                line.clear();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if first.is_empty() {
                    first = line.clone();
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let _ = r.read_exact(&mut vec![0; len]);
            if first.contains("sendMail") {
                n.fetch_add(1, Ordering::SeqCst);
            }
            let _ = (&st).write_all(b"HTTP/1.1 202 Accepted\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}");
        }
    });
    ergon_rs::plugin_cloud::save_oauth_app_config(&cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    ergon_rs::secret_store::set_secret(&cfg.data_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(cfg.data_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "me@demo.example", "scopes": "Mail.Send", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": ergon_rs::secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();

    let args = json!({"to": "pat@demo.example", "subject": "Delivery", "body": "See you Friday."});
    let send = || ergon_rs::plugins::execute_plugin_action(&cfg, "outlook-mail", "send_mail", None, &args, "").unwrap().0;
    let pending = |kind: &str| records::load_decisions(&cfg.data_dir).into_iter().find(|d| d["status"] == "pending" && d["kind"] == kind);
    send();
    let first = pending("plugin_action").unwrap();
    // The person is asked in words: who, what about, what it says.
    assert_eq!(first["title"], "Send this email?");
    assert_eq!(first["summary"], "Email to pat@demo.example: Delivery");
    assert_eq!(first["detail"], "To: pat@demo.example\nSubject: Delivery\n\nSee you Friday.");
    records::resolve_decision(&cfg, first["id"].as_str().unwrap(), false).unwrap();
    for _ in 0..5 {
        assert!(send().contains("parked"), "held until trusted");
        let id = pending("plugin_action").unwrap()["id"].as_str().unwrap().to_string();
        records::resolve_decision(&cfg, &id, true).unwrap();
    }
    let offer = pending("trust_offer").expect("offered after five")["id"].as_str().unwrap().to_string();
    records::resolve_decision(&cfg, &offer, true).unwrap();
    let before = sent.load(Ordering::SeqCst);
    let out = send();
    assert!(!out.contains("parked"), "{out}");
    assert_eq!(sent.load(Ordering::SeqCst), before + 1, "{out}");
}
