//! The company's own server run through Coolify, and the website edited by agents. The server is the real
//! Ergon on a loopback port; the only stand-ins are at the outside edge: a Coolify that records the calls it
//! gets, and a git "origin" that is a real bare repository on disk. Nothing may reach either before a yes.

use ergon_rs::{execute_tool, execute_tool_full, library::Library, serve, Config, Person, ToolCtx};
use std::sync::Mutex as StdMutex;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::{Arc, Mutex};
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

type Seen = Arc<Mutex<Vec<(String, String, String, String)>>>; // method, path and query, authorization, body

/// A Coolify that answers 200 and remembers every call.
fn fake_coolify() -> (SocketAddr, Seen) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen: Seen = Arc::default();
    let s2 = seen.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut first = String::new();
            r.read_line(&mut first).unwrap();
            let (mut auth, mut len) = (String::new(), 0usize);
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
                let low = h.to_lowercase();
                if let Some(v) = low.strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                if low.starts_with("authorization:") { auth = h[14..].trim().to_string(); }
            }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let mut it = first.split_whitespace();
            s2.lock().unwrap().push((it.next().unwrap_or("").into(), it.next().unwrap_or("").into(), auth, String::from_utf8_lossy(&body).into()));
            let out = r#"{"message":"queued"}"#;
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    (addr, seen)
}

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn pending(addr: SocketAddr, kind: &str) -> Vec<Value> {
    let (_, brief) = call(addr, "GET", "/api/brief", &Value::Null);
    brief["pending_decisions"].as_array().cloned().unwrap_or_default().into_iter().filter(|d| d["kind"] == kind).collect()
}

#[test]
fn deploys_new_databases_and_website_changes_reach_the_server_only_after_a_yes() {
    std::env::set_var("ERGON_MODE", "manager");
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1"); // the stand-in Coolify is on this computer
    let root = std::env::temp_dir().join(format!("ergon-coolify-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9".into(), model_id: "offline".into(), api_key: None };
    c.ensure_dirs().unwrap();
    let pc = c.person_config(&Person { id: "default".into(), name: "You".into(), role: String::new() });
    pc.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let cc = c.clone();
    std::thread::spawn(move || { let _ = serve(l, cc); });
    std::thread::sleep(Duration::from_millis(80));
    let (coolify, seen) = fake_coolify();
    let ctx = ToolCtx { library: Arc::new(StdMutex::new(Library::load(&c.data_dir))), root_data_dir: c.data_dir.clone(), person_id: "default".into() };

    // The admin saves two Coolify connectors, both asking for a yes: deploy the website app, create a database.
    let base = format!("http://127.0.0.1:{}/api/v1", coolify.port());
    for body in [
        json!({"name": "Coolify: deploy website", "kind": "rest_api", "method": "POST", "url": format!("{base}/deploy?uuid=site-1"), "headers_template": {"Authorization": "Bearer {{secret:coolify}}"}, "require_approval": true, "secrets": {"coolify": "tok-123"}}),
        json!({"name": "Coolify: new Postgres", "kind": "rest_api", "method": "POST", "url": format!("{base}/databases/postgresql"), "headers_template": {"Authorization": "Bearer {{secret:coolify}}"}, "require_approval": true, "secrets": {"coolify": "tok-123"}}),
    ] {
        let (st, r) = call(addr, "POST", "/api/connectors/outbound", &body);
        assert_eq!(st, 201, "{r}");
    }
    let (_, list) = call(addr, "GET", "/api/connectors", &Value::Null);
    let id_of = |name: &str| list["outbound"].as_array().or(list["connectors"].as_array()).unwrap().iter().find(|x| x["name"] == name).unwrap()["id"].as_str().unwrap().to_string();
    let (deploy, db) = (id_of("Coolify: deploy website"), id_of("Coolify: new Postgres"));

    // An agent asks for a deploy and for a database. Both wait; Coolify has heard nothing.
    execute_tool(&pc, "invoke_connector", &json!({"connector_id": deploy, "payload": {}})).unwrap();
    execute_tool(&pc, "invoke_connector", &json!({"connector_id": db, "payload": {"name": "orders", "server_uuid": "srv-1", "project_uuid": "p-1", "environment_name": "production"}})).unwrap();
    assert!(seen.lock().unwrap().is_empty(), "nothing may reach Coolify before a yes");
    let held = pending(addr, "connector_delivery");
    assert_eq!(held.len(), 2, "{held:?}");
    for d in &held {
        assert_eq!(call(addr, "POST", &format!("/api/decisions/{}/approve", d["id"].as_str().unwrap()), &Value::Null).0, 200);
    }
    {
        let s = seen.lock().unwrap();
        assert_eq!(s.len(), 2, "{s:?}");
        let d = s.iter().find(|x| x.1.starts_with("/api/v1/deploy")).expect("deploy call");
        assert_eq!((d.0.as_str(), d.1.as_str(), d.2.as_str()), ("POST", "/api/v1/deploy?uuid=site-1", "Bearer tok-123"));
        let p = s.iter().find(|x| x.1 == "/api/v1/databases/postgresql").expect("database call");
        assert_eq!((p.0.as_str(), p.2.as_str()), ("POST", "Bearer tok-123"));
        assert!(p.3.contains("\"orders\"") && p.3.contains("srv-1"), "{}", p.3);
    }

    // The website: a real git folder, with a real bare repository as its origin.
    let origin = root.join("site.git");
    git(&root, &["init", "--bare", "-b", "main", origin.to_str().unwrap()]);
    let site = pc.workspace_dir.join("website");
    git(&root, &["clone", origin.to_str().unwrap(), site.to_str().unwrap()]);
    git(&site, &["checkout", "-b", "main"]);
    std::fs::write(site.join("index.html"), "<h1>Old</h1>").unwrap();
    git(&site, &["add", "-A"]);
    git(&site, &["commit", "-m", "start"]);
    git(&site, &["push", "origin", "main"]);
    let origin_log = || git(&origin, &["log", "--format=%s", "main"]);
    assert_eq!(execute_tool_full(&pc, &ctx, "publish_website", &json!({})).unwrap_err(), "nothing on the website has changed, so there is nothing to publish");

    // The agent edits two pages and asks to publish. A card lists them; the repository and Coolify are untouched.
    std::fs::write(site.join("index.html"), "<h1>New hours</h1>").unwrap();
    std::fs::write(site.join("about.html"), "<h1>About us</h1>").unwrap();
    let calls_before = seen.lock().unwrap().len();
    execute_tool_full(&pc, &ctx, "publish_website", &json!({"deploy_connector": deploy})).unwrap();
    let cards = pending(addr, "site_publish");
    assert_eq!(cards.len(), 1);
    let words = cards[0]["steps"].to_string();
    assert!(words.contains("index.html") && words.contains("about.html"), "{words}");
    assert_eq!(origin_log().trim(), "start");
    assert_eq!(seen.lock().unwrap().len(), calls_before);

    // A no leaves the website alone.
    let id = cards[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(addr, "POST", &format!("/api/decisions/{id}/deny"), &Value::Null).0, 200);
    assert_eq!(origin_log().trim(), "start");
    assert_eq!(seen.lock().unwrap().len(), calls_before);

    // Ask again and say yes: the commit reaches origin with the new text, and Coolify is told to deploy once.
    execute_tool_full(&pc, &ctx, "publish_website", &json!({"deploy_connector": deploy})).unwrap();
    let id = pending(addr, "site_publish")[0]["id"].as_str().unwrap().to_string();
    assert_eq!(call(addr, "POST", &format!("/api/decisions/{id}/approve"), &Value::Null).0, 200);
    assert_eq!(origin_log().lines().next().unwrap(), "Website update approved in Ergon");
    assert!(git(&origin, &["show", "main:index.html"]).contains("New hours"));
    assert!(git(&origin, &["show", "main:about.html"]).contains("About us"));
    let s = seen.lock().unwrap();
    assert_eq!(s.len(), calls_before + 1);
    assert_eq!((s.last().unwrap().1.as_str(), s.last().unwrap().2.as_str()), ("/api/v1/deploy?uuid=site-1", "Bearer tok-123"));
    drop(s);
    // The same card cannot publish twice.
    assert_eq!(call(addr, "POST", &format!("/api/decisions/{id}/approve"), &Value::Null).0, 400);
    assert_eq!(seen.lock().unwrap().len(), calls_before + 1);
    let _ = std::fs::remove_dir_all(&root);
}
