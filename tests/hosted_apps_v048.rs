//! Integration & unit tests for generic Hosted / Companion Shared App support:
//! 1. `library::validate_app_url` safety guarantees
//! 2. `ERGON_EXTRA_LIBRARY_FILE` loading + `auto_install: true` surfacing in `GET /api/suite`
//! 3. `POST /api/suite/remove` permanent override of `auto_install` (`removed_ids`) + `POST /api/suite/install` re-enable
//! 4. `POST /api/library/apps` admin RBAC (`403` employee, `400` bad input, `200` admin publish)
//! 5. `tripwire::csp_for_html` `frame-src` + `frame-ancestors 'none'` guarantees

use ergon_rs::{library, serve_with_gate, tripwire, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
static ENV_LOCK: Mutex<()> = Mutex::new(());

struct TestEnv {
    root: PathBuf,
    cfg: Config,
}

impl TestEnv {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base.join("test-data").join(format!(
            "hosted-apps-{}-{}-{label}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let workspace_dir = data_dir.join("workspace");
        let memory_path = data_dir.join("memory.md");
        let cfg = Config {
            data_dir,
            workspace_dir,
            memory_path,
            model_base_url: "http://127.0.0.1:9/v1".to_string(),
            model_id: "stub".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        Self { root, cfg }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct EnvVarGuard {
    key: &'static str,
    prev: Option<std::ffi::OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, val: &Path) -> Self {
        let prev = std::env::var_os(key);
        std::env::set_var(key, val);
        Self { key, prev }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        if let Some(ref old) = self.prev {
            std::env::set_var(self.key, old);
        } else {
            std::env::remove_var(self.key);
        }
    }
}

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResp {
    fn session_cookie(&self) -> Option<String> {
        for (k, v) in &self.headers {
            if k.eq_ignore_ascii_case("set-cookie") {
                if let Some(first) = v.split(';').next() {
                    if first.trim().starts_with("ergon_session=") {
                        return Some(first.trim().to_string());
                    }
                }
            }
        }
        None
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("invalid JSON ({}): {e}\n{}", self.status, self.body))
    }
}

fn spawn_server(cfg: Config) -> SocketAddr {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, None);
    });
    for _ in 0..50 {
        if TcpStream::connect(addr).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    addr
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let payload = body
        .as_ref()
        .map(|b| serde_json::to_string(b).unwrap())
        .unwrap_or_default();
    let mut raw = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n");
    if let Some(c) = cookie {
        raw.push_str(&format!("Cookie: {c}\r\n"));
    }
    if !payload.is_empty() || matches!(method, "POST" | "PUT" | "PATCH") {
        raw.push_str("Content-Type: application/json\r\n");
        raw.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    raw.push_str("\r\n");
    raw.push_str(&payload);
    stream.write_all(raw.as_bytes()).unwrap();
    stream.flush().unwrap();

    let mut bytes = Vec::new();
    let _ = stream.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status_line = lines.next().unwrap_or("HTTP/1.1 500");
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let headers = lines
        .filter_map(|l| {
            l.split_once(':')
                .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        })
        .collect();
    HttpResp {
        status,
        headers,
        body: resp_body.to_string(),
    }
}

fn setup_admin_and_employee(addr: SocketAddr) -> (String, String) {
    let r = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        Some(json!({
            "username": "admin",
            "password": "AdminPassword123!",
            "display_name": "Admin Owner",
        })),
    );
    assert_eq!(r.status, 201, "setup failed: {}", r.body);
    let admin_cookie = r.session_cookie().expect("admin cookie");

    let cu = http_req(
        addr,
        "POST",
        "/api/auth/users",
        Some(&admin_cookie),
        Some(json!({
            "username": "alice",
            "password": "UserPassword123!",
            "display_name": "Alice",
            "role": "member",
        })),
    );
    assert_eq!(cu.status, 201, "create alice failed: {}", cu.body);

    let login = http_req(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(json!({ "username": "alice", "password": "UserPassword123!" })),
    );
    assert_eq!(login.status, 200, "alice login failed: {}", login.body);
    let alice_cookie = login.session_cookie().expect("alice cookie");

    (admin_cookie, alice_cookie)
}

#[test]
fn validate_app_url_accepts_safe_and_rejects_dangerous() {
    assert_eq!(library::validate_app_url("").unwrap(), "");
    assert_eq!(library::validate_app_url("   ").unwrap(), "");
    assert_eq!(library::validate_app_url("/board/").unwrap(), "/board/");
    assert_eq!(
        library::validate_app_url("https://apps.example.com/board").unwrap(),
        "https://apps.example.com/board"
    );
    assert_eq!(
        library::validate_app_url("http://127.0.0.1:4173/portal").unwrap(),
        "http://127.0.0.1:4173/portal"
    );

    assert!(library::validate_app_url("javascript:alert(1)").is_err());
    assert!(library::validate_app_url("data:text/html,<script>").is_err());
    assert!(library::validate_app_url("//evil.example.com/x").is_err());
    assert!(library::validate_app_url("ftp://example.com/file").is_err());
    assert!(library::validate_app_url("https://example.com/\nbad").is_err());
}

#[test]
fn csp_for_html_permits_hosted_frames_without_clickjacking() {
    let csp = tripwire::csp_for_html_with_origins(
        "<html><body><script>console.log(1)</script></body></html>",
        &["https://apps.example.com".to_string()],
        true,
    );
    assert!(
        csp.contains("frame-src 'self' http://127.0.0.1:* http://localhost:* https://apps.example.com;"),
        "expected strict allowlisted frame-src in CSP, got: {csp}"
    );
    assert!(
        !csp.contains("frame-src 'self' https:"),
        "must not allow wildcard https: frames in CSP: {csp}"
    );
    assert!(
        csp.contains("frame-ancestors 'none'"),
        "expected frame-ancestors 'none' in CSP, got: {csp}"
    );
}

#[test]
fn extra_library_file_auto_install_and_permanent_remove() {
    let _guard = ENV_LOCK.lock().unwrap();
    let env = TestEnv::new("extra-lib");
    let extra_path = env.root.join("extra-library.json");
    std::fs::write(
        &extra_path,
        serde_json::to_string_pretty(&json!({
            "items": [{
                "id": "company-ops-board",
                "kind": "app",
                "name": "Company Ops Board",
                "description": "Shared operational kanban board",
                "url": "http://127.0.0.1:4173/ops/",
                "agent_tools_url": "http://127.0.0.1:4173/api/tools",
                "auto_install": true,
                "author": "company"
            }]
        }))
        .unwrap(),
    )
    .unwrap();

    let _env_guard = EnvVarGuard::set("ERGON_EXTRA_LIBRARY_FILE", &extra_path);
    let addr = spawn_server(env.cfg.clone());

    let (_admin_cookie, alice_cookie) = setup_admin_and_employee(addr);
    // Clear env override once the server has booted and served requests.
    drop(_env_guard);

    // 1. Extra app appears in library with hosted fields
    let lib_resp = http_req(addr, "GET", "/api/library", Some(&alice_cookie), None);
    assert_eq!(lib_resp.status, 200);
    let lib_json = lib_resp.json();
    let board_item = lib_json["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["id"] == "company-ops-board")
        .expect("extra library app should be loaded");
    assert_eq!(board_item["url"], "http://127.0.0.1:4173/ops/");
    assert_eq!(
        board_item["agent_tools_url"],
        "http://127.0.0.1:4173/api/tools"
    );
    assert_eq!(board_item["auto_install"], true);

    // 2. auto_install: true automatically surfaces in employee's GET /api/suite
    let suite_resp = http_req(addr, "GET", "/api/suite", Some(&alice_cookie), None);
    assert_eq!(suite_resp.status, 200);
    assert!(
        suite_resp.json()["installed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == "company-ops-board"),
        "auto_install item must appear in GET /api/suite"
    );

    // 3. Removing it hides it permanently across subsequent GET /api/suite calls
    let rm_resp = http_req(
        addr,
        "POST",
        "/api/suite/remove",
        Some(&alice_cookie),
        Some(json!({ "item_id": "company-ops-board" })),
    );
    assert_eq!(rm_resp.status, 200);

    let suite_after_rm = http_req(addr, "GET", "/api/suite", Some(&alice_cookie), None);
    assert_eq!(suite_after_rm.status, 200);
    assert!(
        !suite_after_rm.json()["installed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["id"] == "company-ops-board"),
        "removed auto_install item must stay removed in GET /api/suite"
    );

    // 4. Re-installing manually brings it back
    let re_resp = http_req(
        addr,
        "POST",
        "/api/suite/install",
        Some(&alice_cookie),
        Some(json!({ "item_id": "company-ops-board" })),
    );
    assert_eq!(re_resp.status, 200);

    let suite_after_re = http_req(addr, "GET", "/api/suite", Some(&alice_cookie), None);
    assert!(suite_after_re.json()["installed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "company-ops-board"));
}

#[test]
fn publish_hosted_app_route_enforces_admin_rbac_and_validation() {
    let env = TestEnv::new("publish-rbac");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, alice_cookie) = setup_admin_and_employee(addr);

    // Non-admin employee -> 403
    let forbidden = http_req(
        addr,
        "POST",
        "/api/library/apps",
        Some(&alice_cookie),
        Some(json!({
            "name": "Unauthorized App",
            "description": "Should not register",
            "url": "https://apps.example.com/unauth",
            "auto_install": true,
        })),
    );
    assert_eq!(
        forbidden.status, 403,
        "non-admin publish should return 403, got {}: {}",
        forbidden.status, forbidden.body
    );

    // Admin with unsafe URL -> 400
    let bad_url = http_req(
        addr,
        "POST",
        "/api/library/apps",
        Some(&admin_cookie),
        Some(json!({
            "name": "Bad Scheme App",
            "description": "Blocked scheme",
            "url": "javascript:alert(1)",
        })),
    );
    assert_eq!(bad_url.status, 400, "unsafe url should return 400");

    // Admin with valid hosted app -> 200 and auto-installed for employees
    let ok_resp = http_req(
        addr,
        "POST",
        "/api/library/apps",
        Some(&admin_cookie),
        Some(json!({
            "name": "Field Dispatch Portal",
            "description": "Live dispatch scheduling companion",
            "url": "https://dispatch.example.com/",
            "agent_tools_url": "https://dispatch.example.com/api/agent-tools",
            "auto_install": true,
        })),
    );
    assert_eq!(ok_resp.status, 200, "admin publish failed: {}", ok_resp.body);
    let ok_json = ok_resp.json();
    assert_eq!(ok_json["item"]["id"], "field-dispatch-portal");
    assert_eq!(ok_json["item"]["url"], "https://dispatch.example.com/");
    assert_eq!(
        ok_json["item"]["agent_tools_url"],
        "https://dispatch.example.com/api/agent-tools"
    );
    assert_eq!(ok_json["item"]["auto_install"], true);

    // Employee immediately sees the auto_install app in their suite
    let suite_resp = http_req(addr, "GET", "/api/suite", Some(&alice_cookie), None);
    assert_eq!(suite_resp.status, 200);
    assert!(suite_resp.json()["installed"]
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "field-dispatch-portal"));
}

#[test]
fn app_agent_message_and_deduplicated_click_off_relay() {
    let env = TestEnv::new("app-agent-relay");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, alice_cookie) = setup_admin_and_employee(addr);

    // Register a generic hosted companion app
    let pub_resp = http_req(
        addr,
        "POST",
        "/api/library/apps",
        Some(&admin_cookie),
        Some(json!({
            "name": "Service Dispatch Board",
            "description": "Shared service bay tracker",
            "url": "https://dispatch.example.com/board/",
            "agent_tools_url": "https://dispatch.example.com/api/tools",
            "auto_install": true,
        })),
    );
    assert_eq!(pub_resp.status, 200, "publish failed: {}", pub_resp.body);
    let app_id = pub_resp.json()["item"]["id"].as_str().unwrap().to_string();

    // 1. /api/apps/{id}/agent-message validation + local_fast response
    let not_found = http_req(
        addr,
        "POST",
        "/api/apps/nonexistent-app/agent-message",
        Some(&alice_cookie),
        Some(json!({ "message": "check bay A" })),
    );
    assert_eq!(not_found.status, 404);

    let blank_msg = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/agent-message"),
        Some(&alice_cookie),
        Some(json!({ "message": "   " })),
    );
    assert_eq!(blank_msg.status, 400);

    let too_big = "x".repeat(8193);
    let oversized_msg = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/agent-message"),
        Some(&alice_cookie),
        Some(json!({ "message": too_big })),
    );
    assert_eq!(oversized_msg.status, 400);

    let t0 = std::time::Instant::now();
    let msg_resp = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/agent-message"),
        Some(&alice_cookie),
        Some(json!({
            "message": "Put Northgate Gym on hold - waiting on dock",
            "context": { "bay": "C", "openJobs": 4 },
        })),
    );
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "local_fast agent-message took {:?}",
        t0.elapsed()
    );
    assert_eq!(msg_resp.status, 200, "agent-message failed: {}", msg_resp.body);
    let mj = msg_resp.json();
    assert_eq!(mj["ok"], true);
    assert_eq!(mj["mode"], "local_fast");
    assert_eq!(mj["app_id"], app_id);
    assert!(mj["reply"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(mj["actions"].is_array());
    assert!(mj["latency_ms"].is_u64());

    // 2. /api/apps/{id}/relay validation + empty no-op
    let relay_404 = http_req(
        addr,
        "POST",
        "/api/apps/nonexistent-app/relay",
        Some(&alice_cookie),
        Some(json!({ "session_id": "s1", "actions": [{"type": "move"}] })),
    );
    assert_eq!(relay_404.status, 404);

    let relay_blank_sid = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/relay"),
        Some(&alice_cookie),
        Some(json!({ "session_id": " ", "actions": [{"type": "move"}] })),
    );
    assert_eq!(relay_blank_sid.status, 400);

    let empty_relay = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/relay"),
        Some(&alice_cookie),
        Some(json!({ "session_id": "sess-empty", "actions": [] })),
    );
    assert_eq!(empty_relay.status, 200);
    assert_eq!(empty_relay.json()["relayed"], false);
    assert_eq!(empty_relay.json()["reason"], "empty");

    // Empty relay must NOT mutate main thread, session board, or Hindsight memory
    let main_before = http_req(addr, "GET", "/api/threads/main", Some(&alice_cookie), None);
    assert_eq!(main_before.status, 200);
    assert_eq!(main_before.json()["messages"].as_array().unwrap().len(), 0);
    let board_before = http_req(addr, "GET", "/api/sessions/board", Some(&alice_cookie), None);
    assert_eq!(board_before.status, 200);
    assert_eq!(board_before.json()["messages"].as_array().unwrap().len(), 0);

    // 3. First non-empty relay writes Main Teammate thread + session_board + Hindsight experience ONCE
    let first_relay = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/relay"),
        Some(&alice_cookie),
        Some(json!({
            "session_id": "sess-relay-1",
            "summary": "Moved Northgate Gym to hold on Bay M and flagged dock wait.",
            "actions": [
                { "type": "status_update", "customer": "Northgate Gym", "status": "hold" },
                { "type": "move_line", "customer": "Northgate Gym", "line": "M" },
            ],
        })),
    );
    assert_eq!(first_relay.status, 200, "first relay failed: {}", first_relay.body);
    let frj = first_relay.json();
    assert_eq!(frj["ok"], true);
    assert_eq!(frj["relayed"], true);
    assert_eq!(frj["session_id"], "sess-relay-1");
    assert_eq!(frj["action_count"], 2);

    let main_after = http_req(addr, "GET", "/api/threads/main", Some(&alice_cookie), None);
    assert_eq!(main_after.status, 200);
    let main_msgs = main_after.json()["messages"].as_array().unwrap().clone();
    assert_eq!(main_msgs.len(), 1, "main thread should receive 1 relay message");
    assert!(
        main_msgs[0]["content"]
            .as_str()
            .unwrap()
            .contains("Northgate Gym"),
        "main thread message should carry relay summary: {:?}",
        main_msgs[0]
    );

    let board_after = http_req(addr, "GET", "/api/sessions/board", Some(&alice_cookie), None);
    assert_eq!(board_after.status, 200);
    let board_msgs = board_after.json()["messages"].as_array().unwrap().clone();
    assert_eq!(board_msgs.len(), 1, "session board should receive 1 relay post");
    assert_eq!(
        board_msgs[0]["from_session"],
        format!("app-agent:{app_id}")
    );
    assert_eq!(board_msgs[0]["to_session"], "main");

    let hindsight_after = http_req(
        addr,
        "GET",
        "/api/memory/hindsight?kind=experience",
        Some(&alice_cookie),
        None,
    );
    assert_eq!(hindsight_after.status, 200);
    let exp_items = hindsight_after.json()["items"].as_array().unwrap().clone();
    assert_eq!(exp_items.len(), 1, "hindsight experience should retain 1 entry");
    assert!(exp_items[0]["content"]
        .as_str()
        .unwrap()
        .contains("Northgate Gym"));

    // 4. Duplicate session_id is deduplicated cleanly with zero duplicate writes
    let dup_relay = http_req(
        addr,
        "POST",
        &format!("/api/apps/{app_id}/relay"),
        Some(&alice_cookie),
        Some(json!({
            "session_id": "sess-relay-1",
            "summary": "Moved Northgate Gym to hold on Bay M and flagged dock wait.",
            "actions": [
                { "type": "status_update", "customer": "Northgate Gym", "status": "hold" },
                { "type": "move_line", "customer": "Northgate Gym", "line": "M" },
            ],
        })),
    );
    assert_eq!(dup_relay.status, 200);
    assert_eq!(dup_relay.json()["ok"], true);
    assert_eq!(dup_relay.json()["relayed"], false);
    assert_eq!(dup_relay.json()["duplicate"], true);

    assert_eq!(
        http_req(addr, "GET", "/api/threads/main", Some(&alice_cookie), None)
            .json()["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        http_req(addr, "GET", "/api/sessions/board", Some(&alice_cookie), None)
            .json()["messages"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        http_req(
            addr,
            "GET",
            "/api/memory/hindsight?kind=experience",
            Some(&alice_cookie),
            None,
        )
        .json()["items"]
        .as_array()
        .unwrap()
        .len(),
        1
    );
}

#[test]
fn generic_repo_contains_zero_client_brand_strings() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let acronym = concat!("rh", "l");
    let full_name = concat!("robert", " h. ", "lord");
    let full_name_no_dot = concat!("robert", " h ", "lord");
    for rel in ["src", "docs"] {
        let dir = manifest_dir.join(rel);
        if !dir.exists() {
            continue;
        }
        let mut stack = vec![dir];
        while let Some(cur) = stack.pop() {
            for entry in std::fs::read_dir(&cur).unwrap().flatten() {
                let p = entry.path();
                if p.is_dir() {
                    stack.push(p);
                } else if let Ok(txt) = std::fs::read_to_string(&p) {
                    let lower = txt.to_lowercase();
                    assert!(
                        !lower.contains(full_name) && !lower.contains(full_name_no_dot),
                        "unexpected client name in {}",
                        p.display()
                    );
                    // Whole-word check for the 3-letter acronym
                    for tok in lower.split(|c: char| !c.is_ascii_alphanumeric()) {
                        assert_ne!(
                            tok,
                            acronym,
                            "unexpected client acronym in {}",
                            p.display()
                        );
                    }
                }
            }
        }
    }
}
