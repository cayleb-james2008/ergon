//! With sign-in on, the desk's prices and customer contracts are limited to the
//! estimator, project managers and admins, and only admins (or a demo-mode
//! server) can inject test mail. Demo logins carry roles that fit the job.

use ergon_rs::{serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value, cookie: Option<&str>) -> (u16, Value, Option<String>) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let ck = cookie.map(|c| format!("Cookie: {c}\r\n")).unwrap_or_default();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n{ck}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    let cookie = head
        .lines()
        .find(|l| l.to_ascii_lowercase().starts_with("set-cookie: ergon_session="))
        .and_then(|l| l.split(':').nth(1)?.split(';').next().map(|c| c.trim().to_string()));
    (status, serde_json::from_str(body).unwrap_or(Value::Null), cookie)
}

#[test]
fn estimates_and_test_mail_are_role_gated_and_demo_logins_fit_their_jobs() {
    let root = std::env::temp_dir().join(format!("ergon-desk-sec-{}", std::process::id()));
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
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve(l, c);
    });
    std::thread::sleep(Duration::from_millis(80));

    let (st, _, admin) = call(addr, "POST", "/api/auth/setup", &json!({"username": "boss", "password": "BossPassword123"}), None);
    assert_eq!(st, 201);
    let admin = admin.unwrap();
    let seed = json!({"demo_password": "DemoPassword123", "smtp": {"host": "127.0.0.1", "port": 1, "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"}});
    let (st, v, _) = call(addr, "POST", "/api/desk/demo/seed", &seed, Some(&admin));
    assert_eq!(st, 201, "{v}");

    let login = |u: &str| {
        let (st, v, ck) = call(addr, "POST", "/api/auth/login", &json!({"username": u, "password": "DemoPassword123"}), None);
        assert_eq!(st, 200, "{u}: {v}");
        (v["user"]["role"].as_str().unwrap().to_string(), ck.unwrap())
    };
    let (joe_role, joe) = login("joe-marino");
    let (dana_role, dana) = login("dana-whitfield");
    let (lena_role, lena) = login("lena-ortiz");
    let (marcus_role, marcus) = login("marcus-bell");
    assert_eq!((joe_role.as_str(), dana_role.as_str(), lena_role.as_str(), marcus_role.as_str()), ("ae", "pm", "office", "installer"));

    // Estimates: the estimator (Dana, a project manager) and the admin; nobody else.
    for (who, ck) in [("joe", &joe), ("lena", &lena), ("marcus", &marcus)] {
        let (st, _, _) = call(addr, "GET", "/api/desk/estimates", &Value::Null, Some(ck));
        assert_eq!(st, 403, "{who} must not see estimates");
    }
    for (who, ck) in [("dana", &dana), ("admin", &admin)] {
        let (st, v, _) = call(addr, "GET", "/api/desk/estimates", &Value::Null, Some(ck));
        assert_eq!(st, 200, "{who}: {v}");
        assert!(v["contracts"]["C-2026-0412"].is_object());
    }

    // Test mail: admin only, unless the server runs in demo mode.
    let mail = json!({"from": "kdoyle@maplegrove-schools.example", "to": "joe@demo-furnishings.example", "subject": "Hello", "body": "Hi Joe, a question about the install date."});
    assert_eq!(call(addr, "POST", "/api/desk/inbound", &mail, Some(&joe)).0, 403);
    assert_eq!(call(addr, "POST", "/api/desk/inbound", &mail, Some(&admin)).0, 201);
    std::env::set_var("ERGON_DEMO_MODE", "1");
    assert_eq!(call(addr, "POST", "/api/desk/inbound", &mail, Some(&joe)).0, 201);
    std::env::remove_var("ERGON_DEMO_MODE");

    // Auto-send is an admin switch, not even the estimator can flip it.
    let auto = json!({"mode": "auto", "confirm": true});
    assert_eq!(call(addr, "POST", "/api/desk/estimating/mode", &auto, Some(&dana)).0, 403);
    assert_eq!(call(addr, "POST", "/api/desk/estimating/mode", &auto, Some(&admin)).0, 200);

    // Setting up the desk (prices, who handles what, the sending mailbox) is admin work;
    // adding a customer's job is also open to the estimator.
    for path in ["/api/desk/setup", "/api/desk/handles"] {
        assert_eq!(call(addr, "POST", path, &json!({"estimator": "joe-marino", "id": "joe-marino"}), Some(&dana)).0, 403, "{path}");
    }
    assert_eq!(call(addr, "GET", "/api/desk/setup", &Value::Null, Some(&joe)).0, 403);
    let job = json!({"customer": "Elm Street Clinic", "contact_email": "office@elm.example", "items": "10 chairs"});
    assert_eq!(call(addr, "POST", "/api/desk/contracts", &job, Some(&joe)).0, 403);
    assert_eq!(call(addr, "POST", "/api/desk/contracts", &job, Some(&dana)).0, 201);

    // Mail views stay personal.
    assert_eq!(call(addr, "GET", "/api/desk/mail?as=dana-whitfield", &Value::Null, Some(&joe)).0, 403);
    assert_eq!(call(addr, "GET", "/api/desk/mail?as=joe-marino", &Value::Null, Some(&joe)).0, 200);
    let _ = std::fs::remove_dir_all(&root);
}
