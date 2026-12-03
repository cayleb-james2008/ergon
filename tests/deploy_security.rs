//! A request from another computer must never be treated as "this machine"
//! just because it sends `Host: localhost`: first-admin setup needs the setup
//! code, and backups and updates are admin-only.

use ergon_rs::Config;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream, UdpSocket};

/// This machine's non-loopback address, found by asking the OS which interface
/// it would use to reach the outside.
fn lan_ip() -> Option<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

fn req(ip: &str, port: u16, method: &str, path: &str, body: Option<&str>, cookie: Option<&str>) -> (u16, String, Option<String>) {
    let mut c = TcpStream::connect((ip, port)).unwrap();
    c.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
    let b = body.unwrap_or("");
    let mut r = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n");
    if body.is_some() {
        r.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    if let Some(ck) = cookie {
        r.push_str(&format!("Cookie: {ck}\r\n"));
    }
    r.push_str("\r\n");
    c.write_all(r.as_bytes()).unwrap();
    c.write_all(b.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = c.read_to_string(&mut raw);
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let cookie = head
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .find_map(|l| l.split(':').nth(1)?.split(';').next().map(|v| v.trim().to_string()))
        .filter(|c| c.starts_with("ergon_session="));
    (status, body.to_string(), cookie)
}

#[test]
fn a_remote_caller_cannot_claim_localhost_setup_backups_or_updates() {
    let Some(lan) = lan_ip() else {
        eprintln!("no non-loopback interface; skipping");
        return;
    };
    std::env::set_var("ERGON_SETUP_CODE", "abcd1234ef");
    let root = std::env::temp_dir().join(format!("ergon-deploy-sec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: "http://127.0.0.1:9/v1".to_string(),
        model_id: "stub".to_string(),
        api_key: None,
    };
    let listener = TcpListener::bind("0.0.0.0:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(listener, cfg, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    let lan = lan.to_string();
    let setup = |ip: &str, code: Option<&str>| {
        let mut b = json!({"username": "boss", "password": "BossPassword123"});
        if let Some(c) = code {
            b["setup_code"] = json!(c);
        }
        req(ip, port, "POST", "/api/auth/setup", Some(&b.to_string()), None)
    };

    // The setup screen is told a code is needed for a remote visitor, not for the machine itself.
    let me: Value = serde_json::from_str(&req(&lan, port, "GET", "/api/auth/me", None, None).1).unwrap();
    assert_eq!(me["setup_code_required"], true);
    let me: Value = serde_json::from_str(&req("127.0.0.1", port, "GET", "/api/auth/me", None, None).1).unwrap();
    assert_eq!(me["setup_code_required"], false);

    // Remote with no code or a wrong code is refused, even though it says Host: localhost.
    assert_eq!(setup(&lan, None).0, 403);
    assert_eq!(setup(&lan, Some("wrongwrong")).0, 403);
    let (st, body, admin) = setup(&lan, Some("abcd1234ef"));
    assert_eq!(st, 201, "{body}");
    let admin = admin.unwrap();

    // Admin makes a regular employee.
    let (st, body, _) = req(
        &lan, port, "POST", "/api/auth/users",
        Some(&json!({"username": "dana", "password": "DanaPass1234", "role": "member"}).to_string()),
        Some(&admin),
    );
    assert_eq!(st, 201, "{body}");
    let (st, body, dana) = req(
        &lan, port, "POST", "/api/auth/login",
        Some(&json!({"username": "dana", "password": "DanaPass1234"}).to_string()),
        None,
    );
    assert_eq!(st, 200, "{body}");
    let dana = dana.unwrap();

    // An employee on another computer cannot reach backups, update controls or the admin contact.
    for (m, p, b) in [
        ("GET", "/api/backups", None),
        ("POST", "/api/backups/run", Some("{}")),
        ("GET", "/api/backups/download?name=x.zip", None),
        ("POST", "/api/backups/restore", Some("{}")),
        ("POST", "/api/update/mode", Some(r#"{"mode":"auto"}"#)),
        ("POST", "/api/update/install", Some("{}")),
    ] {
        let (st, body, _) = req(&lan, port, m, p, b, Some(&dana));
        assert_eq!(st, 403, "employee must be refused {m} {p}: {body}");
    }
    let (st, _, _) = req(
        &lan, port, "PUT", "/api/help/config",
        Some(r#"{"admin_contact":{"email":"evil@example.com"}}"#),
        Some(&dana),
    );
    assert_eq!(st, 403);

    // The admin, signed in from another computer, can manage backups.
    let (st, body, _) = req(&lan, port, "GET", "/api/backups", None, Some(&admin));
    assert_eq!(st, 200, "{body}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn login_throttles_password_spraying_across_accounts() {
    let root = std::env::temp_dir().join(format!("ergon-deploy-spray-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    let cfg = Config {
        data_dir: data.clone(),
        workspace_dir: data.join("workspace"),
        memory_path: data.join("memory.md"),
        model_base_url: "http://127.0.0.1:9/v1".to_string(),
        model_id: "stub".to_string(),
        api_key: None,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(listener, cfg, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (st, _, _) = req("127.0.0.1", port, "POST", "/api/auth/setup", Some(r#"{"username":"boss","password":"BossPassword123"}"#), None);
    assert_eq!(st, 201);
    // One address trying many different usernames hits the address-wide limit.
    let mut limited_at = None;
    for i in 0..80 {
        let b = json!({"username": format!("user{i}"), "password": "nope-nope"}).to_string();
        let (st, _, _) = req("127.0.0.1", port, "POST", "/api/auth/login", Some(&b), None);
        if st == 429 {
            limited_at = Some(i);
            break;
        }
        assert_eq!(st, 401);
    }
    assert!(limited_at.is_some_and(|i| i <= 61), "spraying was never throttled: {limited_at:?}");
    let _ = std::fs::remove_dir_all(&root);
}
