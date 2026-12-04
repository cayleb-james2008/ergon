//! Integration & unit tests for Ergon v0.50 Institutional Workflows:
//! 1. Read-Only Synthesized Context Portfolio (`<person_data_dir>/context/*.md`), Pin/Forget
//!    overrides, HTTP routes (`/api/context/files`, `/api/context/pin`, `/api/context/forget`),
//!    and inbound MCP `ergon://context/<name>` resources + path traversal rejection.
//! 2. Self-Healing Integration & Plain-English Resilience (`self_heal.rs`, OAuth 401 refresh,
//!    ring-buffer cap=100, support ticket escalation, `/api/self-heal/status` & `/recover`).
//! 3. Context-Aware Playbook Guide, Shared Playbooks, Growth & Pulse, and Quick-Schedule endpoints.
//! 4. Deslopify, Objectivity & Multiplayer Guardrails (`quality_bar::evaluate_deslop_and_boundaries`).

use ergon_rs::{
    connectors, context_synthesis, mcp, quality_bar, self_heal, serve_with_gate, support_tickets,
    Config,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempEnv {
    root: PathBuf,
    cfg: Config,
}

impl TempEnv {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base
            .join("test-data")
            .join(format!("inst-v050-{}-{}-{label}", std::process::id(), id));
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

impl Drop for TempEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct EnvGuard {
    prev: Vec<(String, Option<std::ffi::OsString>)>,
}

impl EnvGuard {
    fn set(vars: &[(&str, Option<&str>)]) -> Self {
        let mut prev = Vec::with_capacity(vars.len());
        for (k, v) in vars {
            prev.push(((*k).to_string(), std::env::var_os(k)));
            match v {
                Some(val) => std::env::set_var(k, val),
                None => std::env::remove_var(k),
            }
        }
        Self { prev }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in self.prev.drain(..) {
            match v {
                Some(val) => std::env::set_var(&k, val),
                None => std::env::remove_var(&k),
            }
        }
    }
}

struct HttpRes {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

impl HttpRes {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    fn session_cookie(&self) -> Option<String> {
        self.headers
            .get("set-cookie")
            .and_then(|v| v.split(';').next())
            .map(str::to_string)
    }
}

fn spawn_test_http(cfg: Config) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, None);
    });
    for _ in 0..40 {
        if TcpStream::connect(addr).is_ok() {
            return addr;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    addr
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> HttpRes {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body_bytes = body.map(|s| s.as_bytes()).unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body_bytes.len()
    );
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head_str = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head_str.lines();
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("500")
        .parse::<u16>()
        .unwrap();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    HttpRes {
        status,
        headers,
        body: String::from_utf8_lossy(&raw[split + 4..]).to_string(),
    }
}

#[test]
fn worm_context_portfolio_pin_forget_and_http_routes() {
    let env = TempEnv::new("worm-ctx");
    let person_dir = env.cfg.data_dir.clone();
    std::fs::create_dir_all(person_dir.join("workspace")).unwrap();
    std::fs::write(
        person_dir.join("workspace").join("q4-forecast.csv"),
        "month,rev\nOct,12000\n",
    )
    .unwrap();
    std::fs::write(
        person_dir.join("workspace").join("legacy-temp-dump.csv"),
        "a,b\n1,2\n",
    )
    .unwrap();
    std::fs::write(
        person_dir.join("plugins.json"),
        json!({ "installed": { "slack": { "connected": true } } }).to_string(),
    )
    .unwrap();
    std::fs::write(
        person_dir.join("threads.json"),
        json!({
            "threads": [{
                "id": "t-1",
                "title": "Board Revenue Narrative",
                "messages": [{ "role": "user", "content": "What changed in churn this week?" }]
            }]
        })
        .to_string(),
    )
    .unwrap();

    let addr = spawn_test_http(env.cfg.clone());

    // 1. Explicit synthesis writes digest + 6 WORM markdown files under context/.
    let r_syn = http_req(addr, "POST", "/api/context/synthesize", Some("{}"), None, &[]);
    assert_eq!(r_syn.status, 200, "{}", r_syn.body);
    assert_eq!(r_syn.json()["ok"], true);

    let r_files = http_req(addr, "GET", "/api/context/files", None, None, &[]);
    assert_eq!(r_files.status, 200, "{}", r_files.body);
    let files_json = r_files.json();
    assert_eq!(files_json["ok"], true);
    assert_eq!(files_json["worm"], true);
    assert!(files_json["synthesized_at_ms"].as_u64().unwrap() > 0);
    assert!(
        files_json["next_due_ms"].as_u64().unwrap()
            > files_json["synthesized_at_ms"].as_u64().unwrap()
    );
    let files = files_json["files"].as_array().unwrap();
    assert_eq!(files.len(), 7);
    for f in files {
        assert_eq!(f["read_only"], true);
        assert!(!f["markdown"].as_str().unwrap_or("").is_empty());
    }

    // 2. Reject secret patterns and host paths with HTTP 400 on /api/context/pin.
    let bad_secret = ["use ", "sk-", "live-SECRETVALUE123456"].concat();
    let r_pin_secret = http_req(
        addr,
        "POST",
        "/api/context/pin",
        Some(&json!({ "section": "taste", "note": bad_secret }).to_string()),
        None,
        &[],
    );
    assert_eq!(r_pin_secret.status, 400, "{}", r_pin_secret.body);

    let bad_path = ["/home", "/alice/.ssh/id_rsa"].concat();
    let r_pin_path = http_req(
        addr,
        "POST",
        "/api/context/pin",
        Some(&json!({ "section": "projects", "note": bad_path }).to_string()),
        None,
        &[],
    );
    assert_eq!(r_pin_path.status, 400, "{}", r_pin_path.body);

    // 3. Pin valid preference + forget noisy file.
    let r_pin = http_req(
        addr,
        "POST",
        "/api/context/pin",
        Some(
            &json!({
                "section": "taste",
                "note": "Always include unit economics table with citations"
            })
            .to_string(),
        ),
        None,
        &[],
    );
    assert_eq!(r_pin.status, 200, "{}", r_pin.body);
    assert_eq!(r_pin.json()["pinned"].as_array().unwrap().len(), 1);

    let r_forget = http_req(
        addr,
        "POST",
        "/api/context/forget",
        Some(&json!({ "item": "legacy-temp-dump.csv" }).to_string()),
        None,
        &[],
    );
    assert_eq!(r_forget.status, 200, "{}", r_forget.body);
    assert_eq!(
        r_forget.json()["forgotten"],
        json!(["legacy-temp-dump.csv"])
    );

    let r_files_after = http_req(addr, "GET", "/api/context/files", None, None, &[]);
    let after_json = r_files_after.json();
    let taste_md = after_json["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "taste.md")
        .unwrap()["markdown"]
        .as_str()
        .unwrap();
    assert!(taste_md.contains("Always include unit economics table with citations"));
    let projects_md = after_json["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "projects.md")
        .unwrap()["markdown"]
        .as_str()
        .unwrap();
    assert!(projects_md.contains("q4-forecast.csv"));
    assert!(!projects_md.contains("legacy-temp-dump.csv"));

    // 4. Verify 0600 permissions on context/*.md and context_overrides.json.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (name, _) in context_synthesis::CONTEXT_FILES_ORDER {
            let mode = std::fs::metadata(context_synthesis::context_dir(&person_dir).join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "context/{name} must be 0600");
        }
        let ov_mode = std::fs::metadata(context_synthesis::overrides_path(&person_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(ov_mode, 0o600);
    }

    // 5. Verify strict WORM: normal quality_bar / work log actions never mutate context_overrides.json.
    let ov_before = std::fs::read_to_string(context_synthesis::overrides_path(&person_dir)).unwrap();
    let _ = quality_bar::record_task_run(
        &person_dir,
        &person_dir.join("workspace"),
        "summarize q4 forecast",
        None,
        "run-worm-check",
        "Summarized forecast.",
        &["q4-forecast.csv".to_string()],
    );
    let ov_after = std::fs::read_to_string(context_synthesis::overrides_path(&person_dir)).unwrap();
    assert_eq!(ov_before, ov_after);
}

#[test]
fn inbound_mcp_context_resources_and_traversal_rejection() {
    let env = TempEnv::new("mcp-ctx");
    let addr = spawn_test_http(env.cfg.clone());

    // Setup admin + API key with ["mcp", "read"].
    let r_setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(r#"{"username":"admin","password":"password-1234","display_name":"Admin"}"#),
        None,
        &[],
    );
    assert_eq!(r_setup.status, 201, "{}", r_setup.body);
    let admin_cookie = r_setup.session_cookie().unwrap();
    let admin_pid = r_setup.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string();
    let admin_data_dir = env.cfg.data_dir.join("people").join(&admin_pid);

    let r_key = http_req(
        addr,
        "POST",
        "/api/keys",
        Some(
            &json!({ "name": "mcp-reader", "scopes": ["mcp", "read"], "person_id": admin_pid })
                .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_key.status, 201, "{}", r_key.body);
    let mcp_key = r_key.json()["key"].as_str().unwrap().to_string();

    mcp::set_inbound_enabled(&admin_data_dir, true).unwrap();

    // Synthesize context for admin so context/*.md exists.
    let r_syn = http_req(
        addr,
        "POST",
        "/api/context/synthesize",
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_syn.status, 200, "{}", r_syn.body);

    // resources/list must include the 3 base resources + 6 ergon://context/*.md layers.
    let r_list = http_req(
        addr,
        "POST",
        "/api/mcp/inbound",
        Some(&json!({"jsonrpc": "2.0", "id": 1, "method": "resources/list", "params": {}}).to_string()),
        None,
        &[("Authorization", &format!("Bearer {mcp_key}"))],
    );
    assert_eq!(r_list.status, 200, "{}", r_list.body);
    let resources = r_list.json()["result"]["resources"].as_array().unwrap().clone();
    assert_eq!(resources.len(), 10, "expected 3 base + 7 context layers: {resources:?}");
    let brief_res = resources
        .iter()
        .find(|r| r["uri"] == "ergon://context/brief.md")
        .expect("brief.md resource present");
    assert_eq!(brief_res["mimeType"], "text/markdown");

    // resources/read ergon://context/identity.md succeeds with text/markdown.
    let r_read = http_req(
        addr,
        "POST",
        "/api/mcp/inbound",
        Some(
            &json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "resources/read",
                "params": { "uri": "ergon://context/identity.md" }
            })
            .to_string(),
        ),
        None,
        &[("Authorization", &format!("Bearer {mcp_key}"))],
    );
    assert_eq!(r_read.status, 200, "{}", r_read.body);
    let content = &r_read.json()["result"]["contents"][0];
    assert_eq!(content["mimeType"], "text/markdown");
    assert!(content["text"].as_str().unwrap().contains("Identity & Role"));

    // Path traversal / unknown URIs must be rejected with JSON-RPC -32602.
    for bad_uri in [
        "ergon://context/../threads.json",
        "ergon://context/..%2fsecrets.json",
        "ergon://context/identity.md/../../etc/passwd",
        "ergon://context/unknown.md",
    ] {
        let r_bad = http_req(
            addr,
            "POST",
            "/api/mcp/inbound",
            Some(
                &json!({
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "resources/read",
                    "params": { "uri": bad_uri }
                })
                .to_string(),
            ),
            None,
            &[("Authorization", &format!("Bearer {mcp_key}"))],
        );
        assert_eq!(r_bad.status, 200);
        assert_eq!(
            r_bad.json()["error"]["code"],
            -32602,
            "traversal URI {bad_uri} must fail: {}",
            r_bad.body
        );
    }
}

#[test]
fn self_heal_classification_oauth_recovery_and_support_tickets() {
    let _guard = EnvGuard::set(&[
        ("ERGON_ALLOW_LOCAL_CONNECTORS", Some("1")),
        ("ERGON_FETCH_ALLOW_PRIVATE", Some("1")),
    ]);
    let env = TempEnv::new("self-heal");
    let person_dir = env.cfg.data_dir.clone();

    // 1. Mock OAuth + Webhook server: /hook returns 401 for stale token, 200 after /token refresh.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_addr = listener.local_addr().unwrap();
    let hook_hits = Arc::new(AtomicUsize::new(0));
    let hook_hits_bg = hook_hits.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut req_line = String::new();
            let _ = reader.read_line(&mut req_line);
            let mut content_len = 0usize;
            let mut auth_hdr = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    } else if k.trim().eq_ignore_ascii_case("authorization") {
                        auth_hdr = v.trim().to_string();
                    }
                }
            }
            let mut body = vec![0u8; content_len];
            let _ = reader.read_exact(&mut body);

            if req_line.contains("POST /token") {
                let resp_body = r#"{"access_token":"fresh-access-tok-2","expires_in":3600}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            } else if req_line.contains("POST /hook") {
                hook_hits_bg.fetch_add(1, Ordering::SeqCst);
                if auth_hdr.contains("fresh-access-tok-2") {
                    let resp_body = r#"{"delivered":true}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let resp_body = r#"{"error":"token expired"}"#;
                    let resp = format!(
                        "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                        resp_body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        }
    });

    let policy = ergon_rs::load_workspace_policy(&person_dir);
    let (created, _) = connectors::upsert_outbound_connector(
        &person_dir,
        &json!({
            "name": "CRM Sync",
            "kind": "rest_api",
            "url": format!("http://127.0.0.1:{}/hook", mock_addr.port()),
            "headers_template": {
                "Authorization": "Bearer {{secret:oauth_access_token}}"
            },
            "oauth_config": {
                "token_url": format!("http://127.0.0.1:{}/token", mock_addr.port()),
                "client_id": "crm-client",
                "refresh_token_secret_key": "crm_rt"
            },
            "require_approval": false,
            "secrets": {
                "oauth_access_token": "stale-access-tok-1",
                "crm_rt": "crm-refresh-secret"
            }
        }),
        &policy,
    )
    .unwrap();
    let cid = created["id"].as_str().unwrap().to_string();

    // Seed future expiry so invoke_connector initially uses the stale token and hits 401,
    // triggering automatic OAuth refresh + retry + self-heal event!
    let mut store = serde_json::from_str::<Value>(
        &std::fs::read_to_string(connectors::connectors_path(&person_dir)).unwrap(),
    )
    .unwrap();
    let future_ms = ergon_rs::records::now_millis() + 600_000;
    store["outbound"][0]["oauth_config"]["access_token_expires_ms"] = json!(future_ms);
    std::fs::write(
        connectors::connectors_path(&person_dir),
        serde_json::to_string_pretty(&store).unwrap(),
    )
    .unwrap();

    let outcome =
        connectors::invoke_connector(&env.cfg, &cid, &json!({ "ping": 1 }), None, "t1").unwrap();
    match outcome {
        connectors::InvokeOutcome::Delivered(log) => {
            assert_eq!(log.http_status, Some(200));
        }
        connectors::InvokeOutcome::Held { .. } => panic!("expected immediate delivery"),
    }
    assert_eq!(hook_hits.load(Ordering::SeqCst), 2);

    // 2. HTTP endpoints: /api/self-heal/status and /api/self-heal/recover.
    let addr = spawn_test_http(env.cfg.clone());
    let r_status = http_req(addr, "GET", "/api/self-heal/status", None, None, &[]);
    assert_eq!(r_status.status, 200, "{}", r_status.body);
    let st_json = r_status.json();
    assert_eq!(st_json["ok"], true);
    assert_eq!(st_json["healthy"], true);
    assert_eq!(st_json["auto_recovered_24h"], 1);
    assert_eq!(st_json["needs_attention"], 0);

    // Unrecoverable permission failure with create_ticket: true -> files a sanitized support ticket.
    let secret_leak = ["sk-", "live-DONOTLEAKTHISSECRET"].concat();
    let r_recover = http_req(
        addr,
        "POST",
        "/api/self-heal/recover",
        Some(
            &json!({
                "integration": "NetSuite ERP",
                "error": format!("HTTP 403 Forbidden: permission denied token={secret_leak}"),
                "create_ticket": true
            })
            .to_string(),
        ),
        None,
        &[],
    );
    assert_eq!(r_recover.status, 200, "{}", r_recover.body);
    let rec_json = r_recover.json();
    assert_eq!(rec_json["recovered"], false);
    assert_eq!(rec_json["classification"]["category"], "permission_config");
    assert!(!r_recover.body.contains("DONOTLEAKTHISSECRET"));
    let ticket_id = rec_json["ticket_id"].as_str().expect("support ticket filed");
    let tickets = support_tickets::list_tickets(&env.cfg.data_dir, "default", true);
    assert!(tickets.iter().any(|t| t.id == ticket_id));

    let r_status2 = http_req(addr, "GET", "/api/self-heal/status", None, None, &[]);
    assert_eq!(r_status2.json()["healthy"], false);
    assert_eq!(r_status2.json()["needs_attention"], 1);

    // Verify self_heal_log.json permissions.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(self_heal::self_heal_log_path(&person_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn playbooks_growth_and_quick_schedule_endpoints() {
    let env = TempEnv::new("playbooks-growth");
    let addr = spawn_test_http(env.cfg.clone());

    let r_setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(r#"{"username":"founder","password":"password-1234","display_name":"Founder"}"#),
        None,
        &[],
    );
    assert_eq!(r_setup.status, 201, "{}", r_setup.body);
    let admin_cookie = r_setup.session_cookie().unwrap();

    // 1. Share a playbook breakthrough -> adopt -> fetch ranked recommendations.
    let r_share = http_req(
        addr,
        "POST",
        "/api/playbooks/breakthroughs",
        Some(
            &json!({
                "title": "Weekly Renewal Risk Digest",
                "summary": "Summarizes expiring accounts and usage drops.",
                "prompt": "Review renewals due in 30 days and flag risk.",
                "category": "sales",
                "target_roles": ["all"]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_share.status, 201, "{}", r_share.body);
    let bt_id = r_share.json()["breakthrough"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let r_rec = http_req(
        addr,
        "GET",
        "/api/playbooks/recommendations?limit=4",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_rec.status, 200, "{}", r_rec.body);
    assert_eq!(r_rec.json()["ok"], true);
    assert!(!r_rec.json()["recommendations"].as_array().unwrap().is_empty());

    let r_adopt = http_req(
        addr,
        "POST",
        "/api/playbooks/adopt",
        Some(&json!({ "breakthrough_id": bt_id }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_adopt.status, 200, "{}", r_adopt.body);
    assert_eq!(r_adopt.json()["breakthrough"]["adoption_count"], 1);

    // 2. Growth bottlenecks, experiments, outcome promotion, and synthesize-all.
    let r_bn = http_req(
        addr,
        "POST",
        "/api/management/growth/bottlenecks",
        Some(
            &json!({
                "title": "Cut onboarding time by 40%",
                "owner_role": "all",
                "north_star_metric": "days_to_value",
                "target_delta": "-40%"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_bn.status, 200, "{}", r_bn.body);
    let bn_id = r_bn.json()["bottleneck"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let r_mgmt_growth = http_req(
        addr,
        "GET",
        "/api/management/growth",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_mgmt_growth.status, 200, "{}", r_mgmt_growth.body);
    assert_eq!(r_mgmt_growth.json()["ok"], true);

    let r_emp_growth = http_req(
        addr,
        "GET",
        "/api/growth/overview",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_emp_growth.status, 200, "{}", r_emp_growth.body);
    assert_eq!(r_emp_growth.json()["ok"], true);

    let r_exp = http_req(
        addr,
        "POST",
        "/api/growth/experiments",
        Some(
            &json!({
                "bottleneck_id": bn_id,
                "title": "Day-1 template prefill",
                "hypothesis": "Prefilled starters increase activation",
                "channel": "onboarding",
                "metric_name": "activation_rate",
                "metric_before": 0.45
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_exp.status, 201, "{}", r_exp.body);
    let exp_id = r_exp.json()["experiment"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    let r_out = http_req(
        addr,
        "POST",
        &format!("/api/management/growth/experiments/{exp_id}/outcome"),
        Some(
            &json!({
                "verdict": "win",
                "metric_after": 0.72,
                "note": "Activation jumped from 45% to 72%",
                "promote_to_playbook": true
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_out.status, 200, "{}", r_out.body);
    assert_eq!(r_out.json()["experiment"]["verdict"], "winner");
    assert!(r_out.json()["experiment"]["promoted_breakthrough_id"].is_string());

    let r_syn_all = http_req(
        addr,
        "POST",
        "/api/management/context/synthesize-all",
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_syn_all.status, 200, "{}", r_syn_all.body);
    assert_eq!(r_syn_all.json()["ok"], true);

    let r_sched = http_req(
        addr,
        "POST",
        "/api/routines/quick-schedule",
        Some(
            &json!({
                "name": "Morning Renewal Check",
                "prompt": "Check upcoming renewals and summarize risks.",
                "cadence": "weekdays"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_sched.status, 201, "{}", r_sched.body);
    assert_eq!(r_sched.json()["ok"], true);
}

#[test]
fn deslopify_objectivity_and_multiplayer_guardrails() {
    let env = TempEnv::new("deslop");
    let data_dir = env.cfg.data_dir.clone();
    let ws_dir = data_dir.join("workspace");
    std::fs::create_dir_all(&ws_dir).unwrap();

    // 1. Clean objective output with line citation passes with score 1.0.
    let clean = quality_bar::evaluate_deslop_and_boundaries(
        "Q4 ARR grew 18.4% to $4.2M with net retention at 112% [ledger.csv:L8].",
        true,
    );
    assert!(clean.passed);
    assert_eq!(clean.score, 1.0);
    assert_eq!(clean.findings.len(), 0);

    // 2. AI slop + sycophancy without evidence fails.
    let sloppy = quality_bar::evaluate_deslop_and_boundaries(
        "You're absolutely right! That's a brilliant idea — let's delve into this paradigm shift and unlock the power seamlessly.",
        false,
    );
    assert!(!sloppy.passed);
    assert!(sloppy.slop_count >= 3);
    assert!(sloppy.sycophancy_count >= 2);
    assert_eq!(sloppy.boundary_count, 0);

    // 3. Shared channel hazards: secret + host path + external commitment + private note leak.
    let secret = ["sk-", "live-9988776655443322"].concat();
    let host_path = ["/home", "/carol/private/notes.md"].concat();
    let hazard = format!(
        "From my private notes at {host_path}: I wired $50000 and used {secret} to finalize."
    );
    let personal_only = quality_bar::evaluate_deslop_and_boundaries(&hazard, false);
    assert_eq!(personal_only.boundary_count, 0);

    let shared = quality_bar::evaluate_deslop_and_boundaries(&hazard, true);
    assert!(!shared.passed);
    assert!(shared.boundary_count >= 4);
    assert!(!shared.to_json().to_string().contains("9988776655443322"));

    // 4. Wired into quality_bar::record_task_run: sloppy deliverables score lower than clean ones.
    std::fs::write(
        ws_dir.join("clean.md"),
        "# Weekly Brief\nRevenue rose 12% [rev.csv:L3].\n",
    )
    .unwrap();
    std::fs::write(
        ws_dir.join("slop.md"),
        "# Weekly Brief\nYou're absolutely right! Let's delve into this game-changer paradigm shift seamlessly.\n",
    )
    .unwrap();

    let clean_res = quality_bar::record_task_run(
        &data_dir,
        &ws_dir,
        "weekly brief clean",
        None,
        "r-clean",
        "Revenue rose 12% [rev.csv:L3].",
        &["clean.md".to_string()],
    );
    let slop_res = quality_bar::record_task_run(
        &data_dir,
        &ws_dir,
        "weekly brief slop",
        None,
        "r-slop",
        "You're absolutely right! Brilliant idea.",
        &["slop.md".to_string()],
    );
    assert_eq!(clean_res["deslop_audit"]["passed"], true);
    assert_eq!(slop_res["deslop_audit"]["passed"], false);
    assert!(
        clean_res["score"].as_f64().unwrap() > slop_res["score"].as_f64().unwrap(),
        "clean score {} must beat sloppy score {}",
        clean_res["score"],
        slop_res["score"]
    );
}
