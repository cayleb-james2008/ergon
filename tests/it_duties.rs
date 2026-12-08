//! Proof for the IT desk's standing duties, with stand-ins only: a stand-in Microsoft Graph
//! serves one inbox that holds a real-looking customer mail and a fake one; nothing is sent.

use ergon_rs::{plugin_cloud, secret_store, serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Hits = Arc<Mutex<Vec<(String, String)>>>;

fn decode(s: &str) -> String {
    s.replace("%20", " ").replace("%24", "$")
}

/// Graph stand-in: the inbox is a shared list, newest last.
fn fake_graph(msgs: Arc<Mutex<Vec<Value>>>) -> (SocketAddr, Hits) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let hits: Hits = Arc::default();
    let h = hits.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let (method, target) = { let mut p = line.split_whitespace(); (p.next().unwrap().to_string(), decode(p.next().unwrap())) };
            loop {
                let mut hd = String::new();
                r.read_line(&mut hd).unwrap();
                if hd == "\r\n" || hd.is_empty() { break; }
            }
            h.lock().unwrap().push((method, target.clone()));
            let all = msgs.lock().unwrap().clone();
            let value: Vec<Value> = if target.contains("$top=1&") {
                all.last().cloned().into_iter().collect()
            } else {
                let since = target.split("receivedDateTime ge ").nth(1).and_then(|s| s.split('&').next()).unwrap_or("");
                all.into_iter().filter(|m| m["receivedDateTime"].as_str().unwrap_or("") >= since).collect()
            };
            let body = json!({"value": value}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    (addr, hits)
}

/// A mail server that only counts who connects.
fn smtp_counter() -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    std::thread::spawn(move || for _ in l.incoming().flatten() { c.fetch_add(1, Ordering::SeqCst); });
    (addr, n)
}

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

fn message(id: &str, at: &str, from: &str, subject: &str, body: &str) -> Value {
    json!({"id": id, "receivedDateTime": at, "isDraft": false, "subject": subject,
        "from": {"emailAddress": {"address": from}}, "body": {"contentType": "text", "content": body}})
}


fn world(tag: &str) -> (Config, SocketAddr, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("ergon-duties-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = serve(l, c); });
    std::thread::sleep(Duration::from_millis(60));
    (cfg, addr, root)
}

#[test]
fn a_fake_email_is_held_for_a_yes_or_no_and_a_real_one_is_routed() {
    std::env::remove_var("ERGON_MAIL_SEND");
    let (cfg, addr, root) = world("phish");
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let (smtp, _) = smtp_counter();
    let seed = json!({"smtp": {"host": "127.0.0.1", "port": smtp.port(), "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"}});
    assert_eq!(call(addr, "POST", "/api/desk/demo/seed", &seed).0, 201);
    // Before anything is on, the list says so plainly.
    let mail_row = || {
        let [_, (_, status, detail), _] = ergon_rs::it_duties::coverage(&cfg.data_dir, ergon_rs::records::now_millis());
        json!({"status": status, "detail": detail})
    };
    assert_eq!(mail_row()["status"], "not_covered");

    let inbox = Arc::new(Mutex::new(vec![message("old-1", "2026-12-01T09:00:00Z", "someone@old.example", "Old mail", "Already here")]));
    let (graph, hits) = fake_graph(inbox.clone());
    let joe = cfg.person_config(&ergon_rs::Person { id: "joe-marino".into(), name: "Joe Marino".into(), role: "Account Executive".into() });
    std::fs::create_dir_all(&joe.data_dir).unwrap();
    plugin_cloud::save_oauth_app_config(&cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    secret_store::set_secret(&joe.data_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(joe.data_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "joe@demo-furnishings.example", "scopes": "Mail.Read", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();
    call(addr, "POST", "/api/desk/inbox", &json!({"enabled": true}));
    call(addr, "POST", "/api/desk/inbox/check", &Value::Null);

    let real = message("real-1", "2026-12-06T10:00:00Z", "pat@harborgc.example", "New bid for the harbor project", "Hi Joe, we are opening bids Friday. Can you come to the site visit Thursday?");
    let mut fake = message("fake-1", "2026-12-06T10:05:00Z", "dana@demo-furnishlngs.example", "Urgent: new bank details", "Please wire transfer the deposit to the updated banking details immediately.");
    fake["from"]["emailAddress"]["name"] = json!("Dana Whitfield");
    inbox.lock().unwrap().extend([real, fake]);
    let (st, v) = call(addr, "POST", "/api/desk/inbox/check", &Value::Null);
    assert_eq!(st, 200, "{v}");
    let routed = v["routed"].as_array().unwrap();
    assert_eq!(routed.len(), 2, "{v}");
    assert!(routed.iter().any(|r| r["kind"] == "mail" && r["routing"]["subject"] == "New bid for the harbor project"));
    let held = routed.iter().find(|r| r["kind"] == "held").expect("the fake mail is held");
    assert!(held["reasons"].to_string().contains("did not come from Dana"), "{held}");
    // Only the real one is in the shared mail log: the fake was not routed, drafted or answered.
    let log = call(addr, "GET", "/api/desk/mail?view=audit", &Value::Null).1["mail"].as_array().unwrap().clone();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0]["subject"], "New bid for the harbor project");

    // Joe sees one card, in plain words, with the reasons.
    assert_eq!(call(addr, "POST", "/api/active-person", &json!({"id": "joe-marino"})).0, 200);
    let brief = call(addr, "GET", "/api/brief", &Value::Null).1;
    let card = brief["pending_decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "phish_hold").cloned().expect("card");
    assert_eq!(card["title"], "Hold this email?");
    assert!(card["summary"].as_str().unwrap().contains("looks fake"));
    assert!(card["steps"].as_array().unwrap().len() >= 2);
    let row = mail_row();
    assert_eq!(row["status"], "partly", "{row}");
    assert!(row["detail"].as_str().unwrap().contains("2 checked, 1 held"), "{row}");

    // "It's fine" releases it into normal routing; nothing is answered.
    let id = card["id"].as_str().unwrap();
    let (_, done) = call(addr, "POST", &format!("/api/decisions/{id}/deny"), &Value::Null);
    assert!(done.to_string().contains("sent on"), "{done}");
    assert_eq!(call(addr, "GET", "/api/desk/mail?view=audit", &Value::Null).1["mail"].as_array().unwrap().len(), 2);
    // Only GET reached Microsoft.
    assert!(hits.lock().unwrap().iter().all(|(m, _)| m == "GET"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_weekly_access_review_posts_one_card_for_real_findings_and_stays_quiet_after() {
    let root = std::env::temp_dir().join(format!("ergon-duties-access-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let people = std::sync::RwLock::new(ergon_rs::PeopleState::load(&cfg));
    let auth = ergon_rs::auth::AuthStore::load(&cfg.data_dir);
    let admin = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@x.example"), &people, &cfg).unwrap();
    let idle = auth.create_user("newbie", "Passw0rd-long-1", "member", Some("New Hire"), Some("newbie@x.example"), &people, &cfg).unwrap();
    let gone = auth.create_user("gone", "Passw0rd-long-1", "ae", Some("Gone Person"), Some("gone@x.example"), &people, &cfg).unwrap();
    ergon_rs::auth::create_api_key(&cfg.data_dir, "gone-script", &gone.person_id, ergon_rs::auth::Role::Ae, &["read".to_string()], None).unwrap();
    auth.update_user(&gone.id, &json!({"disabled": true}), &people, &cfg).unwrap();
    // The new hire's account is three weeks old and was never used.
    let users_file = cfg.data_dir.join("auth_users.json");
    let mut doc: Value = serde_json::from_str(&std::fs::read_to_string(&users_file).unwrap()).unwrap();
    for u in doc["users"].as_array_mut().unwrap() {
        if u["id"] == idle.id.as_str() {
            u["created_ms"] = json!(ergon_rs::records::now_millis() - 21 * 86_400_000);
        }
    }
    std::fs::write(&users_file, doc.to_string()).unwrap();
    let auth = ergon_rs::auth::AuthStore::load(&cfg.data_dir);
    let ctx = ergon_rs::it_duties::Ctx { root: &cfg, auth: &auth, people: &people };
    let admin_dir = cfg.person_config(&people.read().unwrap().people.iter().find(|p| p.id == admin.person_id).cloned().unwrap()).data_dir;

    let now = ergon_rs::records::now_millis();
    let mut pings = Vec::new();
    assert_eq!(ergon_rs::it_duties::run_due(&ctx, now, |p, t, _| pings.push((p.to_string(), t.to_string()))), vec!["access_review"]);
    let cards: Vec<Value> = ergon_rs::records::load_decisions(&admin_dir).into_iter().filter(|d| d["kind"] == "it_finding").collect();
    assert_eq!(cards.len(), 1);
    let lines = cards[0]["steps"].to_string();
    assert!(lines.contains("New Hire has an account from 21 days ago and has never signed in"), "{lines}");
    assert!(lines.contains("Gone Person's account is off but still holds 1 access key"), "{lines}");
    assert!(!lines.contains("Only one administrator"), "{lines}");
    assert_eq!(pings.len(), 1);
    // Not due again, and the same findings do not come back as a second card.
    assert!(ergon_rs::it_duties::run_due(&ctx, now + 3_600_000, |_, _, _| {}).is_empty());
    ergon_rs::it_duties::run_due(&ctx, now + 8 * 86_400_000, |_, _, _| {});
    assert_eq!(ergon_rs::records::load_decisions(&admin_dir).iter().filter(|d| d["kind"] == "it_finding").count(), 1);
    // The coverage list says what really ran.
    let [access, _, _] = ergon_rs::it_duties::coverage(&cfg.data_dir, now + 8 * 86_400_000);
    assert!(access.2.contains("last run 0 days ago") && access.2.contains("found"), "{}", access.2);
    // The card is acknowledged with a tap.
    assert_eq!(ergon_rs::it_duties::settle(&cfg, &cards[0], true).as_deref(), Some("Noted."));
    let _ = std::fs::remove_dir_all(&root);
}
