//! Proof for online leads: a lead email is read by the model, priced from the
//! vendor website (the real stand-in, scripts/mock_portal.py), and left as two
//! approvals. Nothing reaches the website or the customer before the estimator
//! says yes; unclear leads become questions, never guessed prices.

use ergon_rs::{serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn http(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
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

/// A tiny server: `reply` decides each response from the request text.
fn serve_with(mut reply: impl FnMut(&str) -> String + Send + 'static) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut b = vec![0; len];
            let _ = r.read_exact(&mut b);
            let out = reply(&String::from_utf8_lossy(&b));
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    addr
}

fn smtp_server() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let g = g.clone();
            std::thread::spawn(move || {
                let mut w = st.try_clone().unwrap();
                let mut r = BufReader::new(st);
                let _ = w.write_all(b"220 mock\r\n");
                let mut line = String::new();
                loop {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let up = line.trim_end().to_ascii_uppercase();
                    if up.starts_with("EHLO") || up.starts_with("HELO") {
                        let _ = w.write_all(b"250-mock\r\n250 AUTH PLAIN LOGIN\r\n");
                    } else if up.starts_with("AUTH") {
                        let _ = w.write_all(b"235 ok\r\n");
                    } else if up == "DATA" {
                        let _ = w.write_all(b"354 go\r\n");
                        let mut msg = String::new();
                        loop {
                            let mut d = String::new();
                            if r.read_line(&mut d).unwrap_or(0) == 0 || d == ".\r\n" {
                                break;
                            }
                            msg += &d;
                        }
                        g.lock().unwrap().push(msg);
                        let _ = w.write_all(b"250 queued\r\n");
                    } else if up == "QUIT" {
                        let _ = w.write_all(b"221 bye\r\n");
                        break;
                    } else {
                        let _ = w.write_all(b"250 ok\r\n");
                    }
                }
            });
        }
    });
    (addr, got)
}

fn chat(content: Value) -> String {
    json!({"choices": [{"message": {"role": "assistant", "content": content.to_string()}}]}).to_string()
}

#[test]
fn a_lead_becomes_a_ticket_and_a_quote_only_after_the_estimator_says_yes() {
    std::env::set_var("ERGON_MAIL_SEND", "on");
    let root = std::env::temp_dir().join(format!("ergon-leads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("workspace"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: "mock".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));

    // The stand-in vendor website, the real script.
    let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut portal = std::process::Command::new("python3").args([concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/mock_portal.py"), &free.to_string()]).spawn().unwrap();
    let portal_addr: SocketAddr = format!("127.0.0.1:{free}").parse().unwrap();
    while TcpStream::connect(portal_addr).is_err() {
        std::thread::sleep(Duration::from_millis(50));
    }

    // The model: first the email read, then the opening line, for each lead in turn.
    let mut turn = 0;
    let model = serve_with(move |_req| {
        turn += 1;
        chat(match turn {
            1 => json!({"is_lead": true, "contact": "Karen Doyle", "email": "kdoyle@maplegrove-schools.example", "org": "Maple Grove Regional High School", "phone": "", "project": "Cafeteria whiteboards and chairs", "items": [{"search": "chairs", "qty": 40}, {"search": "whiteboard", "qty": 2}], "need_by": "August 15", "reason": "asks for a quote"}),
            2 | 4 => json!({"opening": "Hi Karen, thanks for the details, we have what we need."}),
            3 => json!({"is_lead": true, "contact": "Sam Ortiz", "email": "sam@unknown-school.example", "org": "", "phone": "", "project": "New desks", "items": [{"search": "desks", "qty": 0}], "need_by": "", "reason": "asks for a quote"}),
            _ => json!({"is_lead": false, "reason": "a newsletter"}),
        })
    });
    let cfg = Config { model_base_url: format!("http://{model}/v1"), ..cfg };
    let (smtp_addr, smtp) = smtp_server();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve(l, c);
    });
    std::thread::sleep(Duration::from_millis(80));
    let seed = json!({"portal_url": format!("http://{portal_addr}"), "smtp": {"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "u", "password": "p", "from": "estimating@demo-furnishings.example"}});
    assert_eq!(http(addr, "POST", "/api/desk/demo/seed", &seed).0, 201);

    let lead = |from: &str, body: &str| {
        let (st, v) = http(addr, "POST", "/api/desk/inbound", &json!({"from": from, "to": "dana@demo-furnishings.example", "subject": "New website quote request", "body": body}));
        assert_eq!(st, 201, "{v}");
        v
    };
    let tickets = || http(portal_addr, "GET", "/api/tickets", &Value::Null).1["tickets"].as_array().unwrap().len();
    let pending = || {
        assert_eq!(http(addr, "POST", "/api/active-person", &json!({"id": "dana-whitfield"})).0, 200);
        http(addr, "GET", "/api/decisions", &Value::Null).1["decisions"].as_array().unwrap().iter().filter(|d| d["status"] == "pending").cloned().collect::<Vec<_>>()
    };

    // 1. A known school asks for chairs and whiteboards: priced from its own price list, held for approval.
    let v = lead("kdoyle@maplegrove-schools.example", "Hi, we need 40 chairs and 2 whiteboards by August 15. Can you quote?");
    assert_eq!(v["kind"], "lead");
    assert_eq!(v["case"]["status"], "waiting");
    // 40 chairs at $68.00 + 2 whiteboards at ($310.00 + $60.00 install)
    assert_eq!(v["case"]["total_cents"], 40 * 6800 + 2 * 37000);
    assert_eq!(tickets(), 1, "nothing filed on the website before approval");
    assert!(smtp.lock().unwrap().is_empty(), "nothing sent before approval");
    let held = pending();
    assert_eq!(held.len(), 2);
    assert!(held.iter().any(|d| d["summary"].as_str().unwrap().starts_with("File the ticket for Cafeteria whiteboards and chairs")));
    for d in held {
        assert_eq!(http(addr, "POST", &format!("/api/decisions/{}/approve", d["id"].as_str().unwrap()), &Value::Null).0, 200);
    }
    let all = http(portal_addr, "GET", "/api/tickets", &Value::Null).1;
    let t = all["tickets"].as_array().unwrap().last().unwrap().clone();
    assert_eq!((t["id"].as_str().unwrap(), t["account_id"].as_str().unwrap(), t["total_cents"].as_i64().unwrap()), ("TKT-1001", "A-1042", 40 * 6800 + 2 * 37000));
    let mail = smtp.lock().unwrap().join("\n");
    assert!(mail.contains("$3,460.00"), "{mail}");
    assert!(!mail.contains("Hi Karen,\r\n\r\nHi Karen"), "greeted twice: {mail}");
    let list = http(addr, "GET", "/api/desk/leads", &Value::Null).1;
    assert_eq!(list["leads"][0]["status"], "done");

    // 2. An unknown sender with no quantity: a question, no ticket, no price.
    let v = lead("sam@unknown-school.example", "We want new desks, how much?");
    assert_eq!(v["case"]["status"], "needs_info");
    assert!(v["case"]["ticket"].is_null());
    assert!(v["case"]["reply"]["body"].as_str().unwrap().contains("which school or district"));
    assert_eq!(pending().len(), 1);

    // 3. Mail that is not a lead is logged and nothing is held.
    let v = lead("news@vendor.example", "Our new quote request newsletter");
    assert_eq!(v["case"]["status"], "not_a_lead");
    assert_eq!(pending().len(), 1);
    let _ = portal.kill();
}
