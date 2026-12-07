//! Integration tests for Coolify reverse-proxy HTTPS (`ERGON_PUBLIC_URL`,
//! `ERGON_TRUST_PROXY`), per-employee encrypted model keys (`/api/config/personal`),
//! and the `ergon healthcheck` CLI command.

use ergon_rs::{serve, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Multi-env RAII guard holding `ENV_LOCK` across env var mutations.
struct MultiEnvGuard {
    saved: Vec<(&'static str, Option<std::ffi::OsString>)>,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl MultiEnvGuard {
    fn apply(pairs: &[(&'static str, Option<&str>)]) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut saved = Vec::with_capacity(pairs.len());
        for (k, v) in pairs {
            saved.push((*k, std::env::var_os(k)));
            match v {
                Some(val) => unsafe { std::env::set_var(k, val) },
                None => unsafe { std::env::remove_var(k) },
            }
        }
        Self { saved, _lock: lock }
    }
}

impl Drop for MultiEnvGuard {
    fn drop(&mut self) {
        for (k, prev) in &self.saved {
            match prev {
                Some(v) => unsafe { std::env::set_var(k, v) },
                None => unsafe { std::env::remove_var(k) },
            }
        }
    }
}

struct TestDir {
    root: PathBuf,
    cfg: Config,
}

impl TestDir {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ergon-coolify-{}-{}-{label}",
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let workspace_dir = data_dir.join("workspace");
        let memory_path = data_dir.join("memory.md");
        let cfg = Config {
            data_dir,
            workspace_dir,
            memory_path,
            model_base_url: "http://127.0.0.1:9".to_string(),
            model_id: "test-model".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        Self { root, cfg }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn spawn_server(cfg: Config) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(50));
    addr
}

fn http_req_with_headers(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: &str,
    headers: &[(&str, &str)],
) -> (u16, String, Value, String) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let body_bytes = body.as_bytes();
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    let has_host = headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host"));
    if !has_host {
        head.push_str(&format!("Host: 127.0.0.1:{}\r\n", addr.port()));
    }
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body_bytes.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body_bytes.len()
    ));
    stream.write_all(head.as_bytes()).unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).unwrap();
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("HTTP header separator");
    let head_str = String::from_utf8_lossy(&raw[..sep]).to_string();
    let status = head_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_text = String::from_utf8_lossy(&raw[sep + 4..]).to_string();
    let val = serde_json::from_str::<Value>(&body_text).unwrap_or(Value::Null);
    (status, head_str, val, body_text)
}

fn extract_set_cookie_token(head: &str) -> String {
    for line in head.lines() {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("set-cookie") {
                if let Some(rest) = v.trim().strip_prefix("ergon_session=") {
                    return rest.split(';').next().unwrap_or("").to_string();
                }
            }
        }
    }
    String::new()
}

#[test]
fn proxy_https_public_url_cookies_and_oauth_origin() {
    let _env = MultiEnvGuard::apply(&[
        ("ERGON_PUBLIC_URL", Some("https://ergon.coolify.test/")),
        ("ERGON_TRUST_PROXY", Some("1")),
    ]);

    let td = TestDir::new("puburl");
    // Read the code first: the server writes one at start-up, and a race would give two different codes.
    let code = ergon_rs::auth::AuthStore::setup_code(&td.cfg.data_dir).unwrap();
    let addr = spawn_server(td.cfg.clone());

    // Public host is auto-allowed by ERGON_PUBLIC_URL without manual ERGON_ALLOWED_HOSTS
    let (st, _, health, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/health",
        "",
        &[("Host", "ergon.coolify.test"), ("X-Forwarded-Proto", "https")],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(health["tls"], json!(true));
    assert_eq!(health["public_url"], json!("https://ergon.coolify.test"));

    // Behind a proxy sign-in is always on, so an anonymous visitor cannot list connected apps.
    let (st, _, _, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/plugins/oauth/apps",
        "",
        &[("Host", "ergon.coolify.test")],
    );
    assert_eq!(st, 401, "anonymous access behind a proxy must be refused: {raw}");

    // Initial admin setup emits a Secure; session cookie behind the reverse proxy
    let (st, head, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/setup",
        &json!({
            "username": "admin",
            "password": "StrongPassword!123",
            "display_name": "Admin",
            // Through the proxy this is not "someone at the machine": the first-run code is needed.
            "setup_code": code
        })
        .to_string(),
        &[("Host", "ergon.coolify.test"), ("X-Forwarded-Proto", "https")],
    );
    assert_eq!(st, 201, "{raw}");
    assert!(
        head.lines()
            .any(|l| l.to_ascii_lowercase().contains("set-cookie:") && l.contains("Secure")),
        "expected Secure attribute on session cookie:\n{head}"
    );
    let admin_auth = format!("Bearer {}", extract_set_cookie_token(&head));

    // OAuth redirect URI uses https://ergon.coolify.test instead of plain http://
    let (st, _, suites, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/plugins/oauth/apps",
        "",
        &[("Host", "ergon.coolify.test"), ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(
        suites["suites"][0]["redirect_uri"],
        json!("https://ergon.coolify.test/api/plugins/oauth/callback")
    );
}

#[test]
fn ignores_forwarded_proto_when_trust_proxy_disabled() {
    let _env = MultiEnvGuard::apply(&[
        ("ERGON_PUBLIC_URL", None),
        ("SERVICE_URL_ERGON", None),
        ("ERGON_TRUST_PROXY", Some("0")),
    ]);

    let td = TestDir::new("noproxy");
    let addr = spawn_server(td.cfg.clone());

    let (st, _, health, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/health",
        "",
        &[("X-Forwarded-Proto", "https")],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(
        health["tls"],
        json!(false),
        "must not trust spoofed X-Forwarded-Proto when ERGON_TRUST_PROXY is disabled"
    );
}

#[test]
fn per_employee_encrypted_model_key_isolation_and_rbac() {
    let _env = MultiEnvGuard::apply(&[
        ("ERGON_PUBLIC_URL", None),
        ("SERVICE_URL_ERGON", None),
        ("ERGON_TRUST_PROXY", None),
    ]);

    let td = TestDir::new("personal");
    let addr = spawn_server(td.cfg.clone());

    // Setup admin
    let (st, head_admin, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/setup",
        &json!({
            "username": "boss",
            "password": "AdminPassword!123",
            "display_name": "Boss"
        })
        .to_string(),
        &[],
    );
    assert_eq!(st, 201, "{raw}");
    let admin_tok = extract_set_cookie_token(&head_admin);
    let admin_auth = format!("Bearer {admin_tok}");

    // Create two regular employees: alice and bob
    for (uname, dname) in [("alice", "Alice"), ("bob", "Bob")] {
        let (st, _, _, raw) = http_req_with_headers(
            addr,
            "POST",
            "/api/auth/users",
            &json!({
                "username": uname,
                "password": "UserPassword!123",
                "role": "member",
                "display_name": dname
            })
            .to_string(),
            &[("Authorization", &admin_auth)],
        );
        assert_eq!(st, 201, "{raw}");
    }

    // Login as Alice
    let (st, head_alice, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/login",
        &json!({ "username": "alice", "password": "UserPassword!123" }).to_string(),
        &[],
    );
    assert_eq!(st, 200, "{raw}");
    let alice_tok = extract_set_cookie_token(&head_alice);
    let alice_auth = format!("Bearer {alice_tok}");

    // Login as Bob
    let (st, head_bob, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/login",
        &json!({ "username": "bob", "password": "UserPassword!123" }).to_string(),
        &[],
    );
    assert_eq!(st, 200, "{raw}");
    let bob_tok = extract_set_cookie_token(&head_bob);
    let bob_auth = format!("Bearer {bob_tok}");

    // Alice cannot touch company-wide /api/config (403)
    let (st, _, _, _) = http_req_with_headers(
        addr,
        "POST",
        "/api/config",
        r#"{"model_base_url":"https://opencode.ai/inference/go/openai/v1","model_id":"hy4-flash"}"#,
        &[("Authorization", &alice_auth)],
    );
    assert_eq!(st, 403);

    // Employees cannot assign, change or clear any key themselves.
    for (m, path) in [("POST", "/api/config/personal"), ("PUT", "/api/config/personal"), ("DELETE", "/api/config/personal")] {
        let (st, _, _, _) = http_req_with_headers(
            addr,
            m,
            path,
            r#"{"api_key":"sk-self-assigned"}"#,
            &[("Authorization", &alice_auth)],
        );
        assert_eq!(st, 403, "{m} {path}");
    }
    for (m, path) in [("GET", "/api/management/model-keys"), ("POST", "/api/management/model-keys")] {
        let (st, _, _, _) = http_req_with_headers(
            addr,
            m,
            path,
            r#"{"api_key":"sk-self-assigned"}"#,
            &[("Authorization", &alice_auth)],
        );
        assert_eq!(st, 403, "{m} {path}");
    }

    // Admin lists employees: nobody has a key yet.
    let (st, _, list, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/management/model-keys",
        "",
        &[("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    let rows = list["keys"].as_array().unwrap();
    let alice_id = rows.iter().find(|r| r["username"] == "alice").unwrap()["user_id"].as_str().unwrap().to_string();
    assert!(rows.iter().all(|r| r["has_key"] == json!(false)));

    // Admin assigns Alice her seat key; a fake provider accepts exactly that key.
    let seat_key = "sk-opencode-alice-seat-9999";
    let provider = TcpListener::bind("127.0.0.1:0").unwrap();
    let provider_url = format!("http://{}", provider.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in provider.incoming().flatten() {
            let mut conn = conn;
            // Read the whole request (headers and body) before answering, or the client sees a reset.
            let mut raw = Vec::new();
            let mut buf = [0u8; 8192];
            loop {
                let n = conn.read(&mut buf).unwrap_or(0);
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                let Some(end) = text.find("\r\n\r\n") else { if n == 0 { break } else { continue } };
                let len = text[..end].to_ascii_lowercase().split("content-length:").nth(1)
                    .and_then(|v| v.split("\r\n").next()?.trim().parse::<usize>().ok()).unwrap_or(0);
                if n == 0 || raw.len() >= end + 4 + len { break; }
            }
            let req = String::from_utf8_lossy(&raw);
            let good = req.contains(&format!("Bearer {seat_key}"));
            let (status, body) = if good {
                ("200 OK", r#"{"choices":[{"message":{"content":"{\"ok\":true}"}}]}"#.to_string())
            } else {
                ("401 Unauthorized", format!(r#"{{"error":"bad key {}"}}"#, req.split("Bearer ").nth(1).unwrap_or("").split("\r\n").next().unwrap_or("")))
            };
            let _ = write!(conn, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    let assign = |key: &str| {
        http_req_with_headers(
            addr,
            "POST",
            "/api/management/model-keys",
            &json!({"user_id": alice_id, "api_key": key, "model_base_url": provider_url, "model_id": "hy4-flash"}).to_string(),
            &[("Authorization", &admin_auth)],
        )
    };
    let (st, _, row, raw) = assign(seat_key);
    assert_eq!(st, 200, "{raw}");
    assert_eq!(row["has_key"], json!(true));
    assert_eq!(row["key_hint"], json!("…9999"));
    assert_eq!(row["check"]["ok"], json!(true), "{raw}");
    assert!(!raw.contains(seat_key), "full key echoed back");

    // Alice's agent now answers; Bob's still does not.
    let status_of = |auth: &str| {
        http_req_with_headers(addr, "GET", "/api/status", "", &[("Authorization", auth)]).2["model_configured"].clone()
    };
    assert_eq!(status_of(&alice_auth), json!(true));
    assert_eq!(status_of(&bob_auth), json!(false));
    let (_, _, pcfg, _) = http_req_with_headers(addr, "GET", "/api/config/personal", "", &[("Authorization", &alice_auth)]);
    assert_eq!(pcfg["has_personal_key"], json!(true));
    assert!(!pcfg.to_string().contains(seat_key));

    // Encrypted on disk, never plaintext.
    let ov_path = std::fs::read_dir(td.cfg.data_dir.join("people")).unwrap().flatten()
        .map(|e| e.path().join("model_override.json")).find(|p| p.exists()).expect("override on disk");
    let contents = std::fs::read_to_string(&ov_path).unwrap();
    assert!(!contents.contains(seat_key) && contents.contains("vault:person_model:api_key"));

    // Rotating to a key the provider rejects shows up as not working, with the key scrubbed from the error.
    let bad_key = "sk-opencode-alice-rotated-0000";
    let (st, _, row, raw) = assign(bad_key);
    assert_eq!(st, 200, "{raw}");
    assert_eq!(row["check"]["ok"], json!(false));
    assert!(!raw.contains(bad_key), "key leaked in admin view: {raw}");

    // Box watch: admins only; it sees the broken key and the failed sign-ins.
    let (st, _, _, _) = http_req_with_headers(addr, "GET", "/api/management/watch", "", &[("Authorization", &alice_auth)]);
    assert_eq!(st, 403);
    for _ in 0..2 {
        http_req_with_headers(addr, "POST", "/api/auth/login", r#"{"username":"alice","password":"wrong-password"}"#, &[]);
    }
    let (st, _, report, raw) = http_req_with_headers(addr, "GET", "/api/management/watch", "", &[("Authorization", &admin_auth)]);
    assert_eq!(st, 200, "{raw}");
    let get = |id: &str| report["checks"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(get("keys")["status"], json!("bad"), "{raw}");
    assert_eq!(get("signins")["big"], json!("2"), "{raw}");
    assert_eq!(get("host_patching")["status"], json!("na"));
    assert_eq!(report["status"], json!("bad"));

    // Recovery code: amber until an admin confirms it is saved; only admins can confirm; the key never shows.
    assert_eq!(get("recovery")["status"], json!("warn"), "{raw}");
    let (st, _, _, _) = http_req_with_headers(addr, "POST", "/api/management/watch/recovery-saved", "{}", &[("Authorization", &alice_auth)]);
    assert_eq!(st, 403);
    let (st, _, report, raw) = http_req_with_headers(addr, "POST", "/api/management/watch/recovery-saved", "{}", &[("Authorization", &admin_auth)]);
    assert_eq!(st, 200, "{raw}");
    let rec = report["checks"].as_array().unwrap().iter().find(|c| c["id"] == "recovery").unwrap().clone();
    assert_eq!(rec["status"], json!("ok"), "{raw}");
    for (_, _, code) in ergon_rs::secret_store::recovery_codes(&td.cfg.data_dir).unwrap() {
        assert!(!raw.contains(&code) && !raw.to_lowercase().contains(&code.replace('-', "").to_lowercase()), "key leaked: {raw}");
    }

    // Revoke removes the key and the working-status record.
    let (st, _, row, _) = http_req_with_headers(
        addr,
        "POST",
        "/api/management/model-keys/revoke",
        &json!({"user_id": alice_id}).to_string(),
        &[("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200);
    assert_eq!(row["has_key"], json!(false));
    assert_eq!(status_of(&alice_auth), json!(false));
}

#[test]
fn healthcheck_cli_exits_zero_when_healthy_and_nonzero_when_down() {
    let td = TestDir::new("hc");
    let addr = spawn_server(td.cfg.clone());
    let bin = env!("CARGO_BIN_EXE_ergon");

    let ok_out = Command::new(bin)
        .args(["healthcheck", "--port", &addr.port().to_string(), "--json"])
        .output()
        .unwrap();
    assert!(
        ok_out.status.success(),
        "expected exit 0 from healthcheck, stderr: {}",
        String::from_utf8_lossy(&ok_out.stderr)
    );

    // Unused closed port must fail cleanly
    let closed_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);
    let fail_out = Command::new(bin)
        .args(["healthcheck", "--port", &closed_port.to_string()])
        .output()
        .unwrap();
    assert!(!fail_out.status.success(), "expected non-zero exit when port is down");
}

#[test]
fn coolify_admin_rbac_for_backups_diagnostics_and_security() {
    let _env = MultiEnvGuard::apply(&[
        ("ERGON_PUBLIC_URL", Some("https://ergon.coolify.test")),
        ("ERGON_TRUST_PROXY", Some("1")),
    ]);

    let td = TestDir::new("coolify-rbac");
    // Read the code first: the server writes one at start-up, and a race would give two different codes.
    let code = ergon_rs::auth::AuthStore::setup_code(&td.cfg.data_dir).unwrap();
    let addr = spawn_server(td.cfg.clone());
    let host_hdr = ("Host", "ergon.coolify.test");

    // Setup admin
    let (st, head_admin, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/setup",
        &json!({
            "username": "admin",
            "password": "StrongAdminPassword!123",
            "display_name": "Admin",
            // Through the proxy this is not "someone at the machine": the first-run code is needed.
            "setup_code": code
        })
        .to_string(),
        &[host_hdr, ("X-Forwarded-Proto", "https")],
    );
    assert_eq!(st, 201, "{raw}");
    let admin_auth = format!("Bearer {}", extract_set_cookie_token(&head_admin));

    // Create regular member employee
    let (st, _, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/users",
        &json!({
            "username": "emp",
            "password": "EmployeePassword!123",
            "role": "member",
            "display_name": "Employee"
        })
        .to_string(),
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 201, "{raw}");
    let (st, head_emp, _, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/auth/login",
        &json!({"username": "emp", "password": "EmployeePassword!123"}).to_string(),
        &[host_hdr, ("X-Forwarded-Proto", "https")],
    );
    assert_eq!(st, 200, "{raw}");
    let emp_auth = format!("Bearer {}", extract_set_cookie_token(&head_emp));

    // Member gets 403 on backups, diagnostics, and security endpoints
    for (method, path, body) in [
        ("GET", "/api/backups", ""),
        ("POST", "/api/backups/run", "{}"),
        ("POST", "/api/backups/config", r#"{"enabled":true}"#),
        ("POST", "/api/backups/restore", r#"{"name":"x.zip","confirm":true}"#),
        ("GET", "/api/diagnostics/summary", ""),
        ("GET", "/api/diagnostics/bundle", ""),
        ("GET", "/api/security", ""),
        ("POST", "/api/security/policy", r#"{"list":"block","host":"bad.example","add":true}"#),
    ] {
        let (st, _, _, raw) = http_req_with_headers(
            addr,
            method,
            path,
            body,
            &[host_hdr, ("Authorization", &emp_auth)],
        );
        assert_eq!(st, 403, "member must get 403 on {method} {path}: {raw}");
    }

    // Authenticated admin over Coolify domain succeeds on backups, diagnostics, and security
    let (st, _, sec, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/security",
        "",
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(sec["can_edit"], json!(true));

    let (st, _, diag, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/diagnostics/summary",
        "",
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    assert!(diag["app_version"].is_string());

    let (st, _, run_res, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/backups/run",
        "{}",
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    let snap_name = run_res["backup"]["filename"].as_str().unwrap().to_string();

    let (st, _, list_res, raw) = http_req_with_headers(
        addr,
        "GET",
        "/api/backups",
        "",
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(list_res["can_edit"], json!(true));
    assert!(!list_res["backups"].as_array().unwrap().is_empty());

    let (st, _, rest_res, raw) = http_req_with_headers(
        addr,
        "POST",
        "/api/backups/restore",
        &json!({"name": snap_name, "confirm": true}).to_string(),
        &[host_hdr, ("Authorization", &admin_auth)],
    );
    assert_eq!(st, 200, "{raw}");
    assert_eq!(rest_res["ok"], json!(true));
}
