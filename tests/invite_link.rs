//! One-tap sign-in links, over the real server: who may make one, that it works once,
//! and that a reset ends it.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn http(port: u16, method: &str, path: &str, body: &Value, cookie: &str) -> (u16, Value, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(30))).unwrap();
    let body = body.to_string();
    let cookie = if cookie.is_empty() { String::new() } else { format!("Cookie: {cookie}\r\n") };
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\n{cookie}Content-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let cookie = head
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .filter_map(|l| l.split_once(':').and_then(|(_, v)| v.split(';').next()).map(|c| c.trim().to_string()))
        .find(|c| c.starts_with("ergon_session="))
        .unwrap_or_default();
    (status, serde_json::from_str(rest).unwrap_or(Value::Null), cookie)
}

#[test]
fn a_new_person_signs_in_with_one_tap_and_the_link_dies_after() {
    let root = std::env::temp_dir().join(format!("ergon-invite-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = ergon_rs::Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("data/workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9/v1".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(l, cfg, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let (st, v, admin) = http(port, "POST", "/api/auth/setup", &json!({"username": "admin", "password": "AdminPassword123"}), "");
    assert_eq!(st, 201, "{v}");
    let admin_id = v["user"]["id"].clone();
    let (st, v, _) = http(port, "POST", "/api/auth/users", &json!({"username": "pat", "password": "PatPassword123", "role": "member", "display_name": "Pat Lee"}), &admin);
    assert!(st == 200 || st == 201, "{v}");
    let pat_id = v["user"]["id"].clone();

    let mint = |user: &Value, cookie: &str| http(port, "POST", "/api/management/people/invite", &json!({"user_id": user}), cookie);
    assert_eq!(mint(&pat_id, "").0, 401, "nobody signed out can make a link");
    assert_eq!(mint(&admin_id, &admin).0, 400, "never a link into an administrator");

    let (st, v, _) = mint(&pat_id, &admin);
    assert_eq!(st, 200, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let stored = std::fs::read_to_string(root.join("data/invites.json")).unwrap();
    assert!(!stored.contains(&token), "only the hash is kept");

    let (st, v, cookie) = http(port, "POST", "/api/auth/invite", &json!({"token": token, "peek": true}), "");
    assert_eq!((st, v["name"].as_str(), cookie.as_str()), (200, Some("Pat Lee"), ""), "looking does not sign in or use it up");

    let (st, v, pat) = http(port, "POST", "/api/auth/invite", &json!({"token": token}), "");
    assert_eq!(st, 200, "{v}");
    let (_, me, _) = http(port, "GET", "/api/auth/me", &Value::Null, &pat);
    assert_eq!(me["user"]["username"], "pat", "{me}");
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": token}), "").0, 401, "works once");
    assert_eq!(mint(&pat_id, &admin).0, 400, "no link into an account already in use");

    // Someone added without a password comes in by link, stays a month, and can be sent another.
    let (st, v, _) = http(port, "POST", "/api/management/it/changes", &json!({"kind": "joiner", "name": "Kim Roe", "email": "kim@demo.example", "role": "member"}), &admin);
    assert_eq!(st, 200, "{v}");
    let yes = format!("/api/decisions/{}/approve", v["decision_id"].as_str().unwrap());
    assert_eq!(http(port, "POST", &yes, &json!({}), &admin).0, 200);
    let (_, v, _) = http(port, "GET", "/api/auth/users", &Value::Null, &admin);
    let kim_id = v["users"].as_array().unwrap().iter().find(|u| u["username"] == "kim@demo.example").unwrap()["id"].clone();
    let link = mint(&kim_id, &admin).1["token"].as_str().unwrap().to_string();
    let (st, v, kim) = http(port, "POST", "/api/auth/invite", &json!({"token": link}), "");
    assert_eq!(st, 200, "{v}");
    let sessions = ergon_rs::records::now_millis() + 29 * 86_400_000;
    assert!(v["expires_at_ms"].as_u64().unwrap() > sessions, "{v}");
    let again = mint(&kim_id, &admin).1["token"].as_str().unwrap().to_string();
    let kim_path = format!("/api/auth/users/{}", kim_id.as_str().unwrap());
    assert_eq!(http(port, "PATCH", &kim_path, &json!({"disabled": true}), &admin).0, 200);
    assert_eq!(http(port, "GET", "/api/today", &Value::Null, &kim).0, 401, "turning the account off signs them out");
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": again}), "").0, 401);
    assert_eq!(mint(&pat_id, &pat).0, 403, "an employee cannot make links for people");

    // A password reset by the administrator ends a link nobody used yet.
    let (st, v, _) = http(port, "POST", "/api/auth/users", &json!({"username": "sam", "password": "SamPassword123", "role": "member"}), &admin);
    assert!(st == 200 || st == 201, "{v}");
    let sam_id = v["user"]["id"].clone();
    let first = mint(&sam_id, &admin).1["token"].as_str().unwrap().to_string();
    let second = mint(&sam_id, &admin).1["token"].as_str().unwrap().to_string();
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": first, "peek": true}), "").0, 401, "a newer link replaces the older");
    let path = format!("/api/auth/users/{}", sam_id.as_str().unwrap());
    assert_eq!(http(port, "PATCH", &path, &json!({"password": "Another-Password-9"}), &admin).0, 200);
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": second}), "").0, 401, "a reset ends open links");

    let third = mint(&sam_id, &admin).1["token"].as_str().unwrap().to_string();
    assert_eq!(http(port, "POST", "/api/auth/login", &json!({"username": "sam", "password": "Another-Password-9"}), "").0, 200);
    assert_eq!(http(port, "POST", "/api/auth/invite", &json!({"token": third}), "").0, 401, "signing in with the password ends an unused link");
}

#[test]
fn an_expired_link_is_refused_and_stale_links_never_lock_password_sign_in() {
    let root = std::env::temp_dir().join(format!("ergon-invite-exp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let auth = ergon_rs::auth::AuthStore::load(&root);
    let (token, _) = auth.mint_invite("usr_nobody", 0).unwrap();
    for _ in 0..60 {
        assert!(auth.redeem_invite(&token, true, "10.0.0.7").is_err());
    }
    assert_eq!(auth.login_local("who", "wrong-password", "10.0.0.7").unwrap_err().0, 401, "not throttled");
}
