//! Tests for Shared-Suite Recursive Self-Improvement (Harness²) & Best-Tool Agent Defaults:
//! 1. Cross-employee shared tool iteration (`inspect_library_item` -> rejected broken edit ->
//!    passing `improve_library_item` promotion `v1` -> `v2` visible to all employees -> rollback)
//! 2. Native Harness² Experience Memory (`record_lesson` -> `recall_lessons` -> automatic
//!    `system_prompt` injection -> secret rejection -> `GET/POST /api/company/lessons`)
//! 3. Default specialist subagent seeds (`verifier`, `toolsmith`, `communicator`, `researcher`)
//!    with zero client-brand / `"Rune"` leaks.

use ergon_rs::{
    execute_tool_full, harness_memory, library, self_improve, serve_with_gate, system_prompt,
    Config, Person, ToolCtx,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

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
            "harness-rsi-{}-{}-{label}",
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
    let status = lines
        .next()
        .unwrap_or("HTTP/1.1 500")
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

#[test]
fn cross_employee_shared_tool_inspection_improvement_regression_gate_and_rollback() {
    let env = TestEnv::new("cross-emp-rsi");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));

    let alice = Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    };
    let bob = Person {
        id: "bob".to_string(),
        name: "Bob".to_string(),
        role: "ae".to_string(),
    };
    let alice_cfg = env.cfg.person_config(&alice);
    let bob_cfg = env.cfg.person_config(&bob);
    alice_cfg.ensure_dirs().unwrap();
    bob_cfg.ensure_dirs().unwrap();

    // Employee A publishes shared tool v1 (handles normal strings, misses trimming/empty check)
    let v1_src = r#"pub fn main(label) {
    `[TAG:${label}]`
}"#;
    let v1_tests = vec![json!({
        "name": "basic_tag",
        "args": ["urgent"],
        "expect_ok": true,
        "expect_output_contains": "[TAG:urgent]"
    })];
    {
        let mut l = lib.lock().unwrap();
        let item = l
            .publish_tool(
                "Label Tagger",
                "Formats a bracketed tag",
                vec!["label".to_string()],
                v1_src.to_string(),
                v1_tests,
                json!({ "passed": 1, "total": 1 }),
                "alice",
            )
            .unwrap();
        assert_eq!(item.id, "label-tagger");
        assert_eq!(item.version, 1);
        l.save(&env.cfg.data_dir);
    }

    let alice_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };
    let bob_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "bob".to_string(),
    };

    // Employee B inspects Employee A's shared tool
    let inspected: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "inspect_library_item",
            &json!({ "item_id": "label-tagger" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(inspected["ok"], json!(true));
    assert_eq!(inspected["item"]["version"], json!(1));
    assert_eq!(inspected["item"]["author"], json!("alice"));
    assert!(inspected["item"]["source"].as_str().unwrap().contains("[TAG:"));

    // Employee B attempts a broken edit (regresses on existing basic_tag test) -> REJECTED!
    let broken_src = r#"pub fn main(label) {
    "BROKEN_OUTPUT"
}"#;
    let rejected: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "improve_library_item",
            &json!({
                "item_id": "label-tagger",
                "source": broken_src,
                "note": "Accidental regression"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(rejected["promoted"], json!(false));
    assert!(rejected["regressions"].as_u64().unwrap() >= 1);
    assert!(!rejected["detail"].as_str().unwrap().contains("Rune"));

    // v1 MUST still be active
    assert_eq!(lib.lock().unwrap().get("label-tagger").unwrap().version, 1);

    // Employee B submits a passing fix + new regression test -> PROMOTED to v2!
    let v2_src = r#"pub fn main(label) {
    let clean = label.trim().to_uppercase();
    if clean == "" {
        return "[TAG:NONE]";
    }
    `[TAG:${label.trim()}] [${clean}]`
}"#;
    let promoted: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "improve_library_item",
            &json!({
                "item_id": "label-tagger",
                "description": "Formats a trimmed bracketed tag with uppercase normalized suffix",
                "source": v2_src,
                "tests": [{
                    "name": "trim_and_uppercase_suffix",
                    "args": ["  billing  "],
                    "expect_ok": true,
                    "expect_output_contains": "[TAG:billing] [BILLING]"
                }],
                "note": "Trim whitespace and append normalized uppercase tag"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(promoted["promoted"], json!(true), "promote result: {promoted}");
    assert_eq!(promoted["from_version"], json!(1));
    assert_eq!(promoted["to_version"], json!(3));
    assert_eq!(promoted["regressions"], json!(0));
    assert_eq!(promoted["cases_run"], json!(2));

    // Employee A immediately sees promoted v3 and executes it in their suite
    let alice_inspect: Value = serde_json::from_str(
        &execute_tool_full(
            &alice_cfg,
            &alice_ctx,
            "inspect_library_item",
            &json!({ "item_id": "label-tagger" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(alice_inspect["item"]["version"], json!(3));
    assert!(alice_inspect["evolution_log"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["event"] == "promoted" && e["to_version"] == 3));

    execute_tool_full(&alice_cfg, &alice_ctx, "install_item", &json!({ "item_id": "label-tagger" }))
        .unwrap();
    let run_v3 = execute_tool_full(
        &alice_cfg,
        &alice_ctx,
        "label-tagger",
        &json!({ "label": "  review  " }),
    )
    .unwrap();
    assert_eq!(run_v3, "[TAG:review] [REVIEW]");

    // Rollback from v3 -> v1 works cleanly
    let rb = {
        let mut l = lib.lock().unwrap();
        self_improve::manual_rollback(&env.cfg.data_dir, Some(&mut l), "label-tagger").unwrap()
    };
    assert_eq!(rb["from_version"], json!(3));
    assert_eq!(rb["to_version"], json!(1));
    assert_eq!(lib.lock().unwrap().get("label-tagger").unwrap().version, 1);
}

#[test]
fn experience_memory_recall_prompt_injection_secret_rejection_and_http_routes() {
    let env = TestEnv::new("harness-memory");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let alice_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    });
    alice_cfg.ensure_dirs().unwrap();
    let alice_ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };

    // 1. Secret rejection via tool
    assert!(execute_tool_full(
        &alice_cfg,
        &alice_ctx,
        "record_lesson",
        &json!({
            "domain": "auth",
            "cue": "when setting keys",
            "lesson": "use Bearer sk-supersecret1234567890",
        }),
    )
    .is_err());

    // 2. Record valid lessons via tool
    let rec: Value = serde_json::from_str(
        &execute_tool_full(
            &alice_cfg,
            &alice_ctx,
            "record_lesson",
            &json!({
                "domain": "spreadsheets",
                "slug": "invoice-rollup-totals",
                "cue": "when reconciling multi-sheet invoice workbooks",
                "lesson": "use aggregate_vault or query_table for penny-exact totals before PDF export",
                "evidence": "verified 0.00 rounding drift across 120 rows",
                "confidence": 0.95,
                "verdict": "helped"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(rec["ok"], json!(true));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(harness_memory::experience_library_path(&env.cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 3. Recall via tool
    let recalled: Value = serde_json::from_str(
        &execute_tool_full(
            &alice_cfg,
            &alice_ctx,
            "recall_lessons",
            &json!({ "query": "invoice workbook totals", "top": 5 }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(recalled["ok"], json!(true));
    assert_eq!(recalled["count"], json!(1));
    assert_eq!(
        recalled["lessons"][0]["slug"],
        json!("invoice-rollup-totals")
    );

    // 4. Auto-injection in system_prompt
    let prompt = system_prompt(&alice_cfg, &[]);
    assert!(prompt.contains("COMPANY EXPERIENCE LESSONS"));
    assert!(prompt.contains("invoice-rollup-totals"));
    assert!(prompt.contains("CORE WORKFLOW & QUALITY DEFAULTS"));
    assert!(prompt.contains("Check memory_recall"));
    assert!(prompt.contains("browse_library (item_id)"));
    assert!(prompt.contains("improve_library_item"));

    // 5. HTTP GET/POST /api/company/lessons + auth + secret rejection
    let addr = spawn_server(env.cfg.clone());
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        Some(json!({
            "username": "admin",
            "password": "AdminPassword123!",
            "display_name": "Admin",
        })),
    );
    assert_eq!(setup.status, 201);
    let admin_c = setup.session_cookie().unwrap();

    let unauth = http_req(addr, "GET", "/api/company/lessons", None, None);
    assert_eq!(unauth.status, 401);

    let bad_post = http_req(
        addr,
        "POST",
        "/api/company/lessons",
        Some(&admin_c),
        Some(json!({
            "domain": "ops",
            "cue": "deploy secret",
            "lesson": "PASSWORD=my-secret-pass",
        })),
    );
    assert_eq!(bad_post.status, 400);

    let ok_post = http_req(
        addr,
        "POST",
        "/api/company/lessons",
        Some(&admin_c),
        Some(json!({
            "domain": "cli",
            "cue": "when inspecting unknown local CLI tools",
            "lesson": "call discover_software first and run_cli_adapter with array args",
            "evidence": "zero shell injection risk",
            "confidence": 0.9,
            "verdict": "helped",
        })),
    );
    assert_eq!(ok_post.status, 201);

    let list = http_req(
        addr,
        "GET",
        "/api/company/lessons?query=discover_software&top=5",
        Some(&admin_c),
        None,
    );
    assert_eq!(list.status, 200);
    assert_eq!(list.json()["count"], json!(1));
    assert_eq!(list.json()["lessons"][0]["domain"], json!("cli"));
}

#[test]
fn specialist_subagents_seeded_cleanly_without_client_name_or_legacy_jargon() {
    let env = TestEnv::new("seeded-subagents");
    let lib = library::Library::load(&env.cfg.data_dir);
    let default_person = Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    };
    let suite = library::starter_suite(&default_person, &lib);

    for id in ["researcher", "verifier", "toolsmith", "communicator"] {
        let item = lib
            .get(id)
            .unwrap_or_else(|| panic!("missing seeded subagent '{id}'"));
        assert_eq!(item.kind, "subagent");
        assert!(
            suite.installed.contains(&id.to_string()),
            "starter_suite should include '{id}': {:?}",
            suite.installed
        );
        let json_str = item.to_json().to_string();
        assert!(
            !json_str.contains(concat!("R", "HL")),
            "subagent {id} leaked client acronym"
        );
        assert!(
            !json_str.contains(concat!("Robert", " H. Lord")),
            "subagent {id} leaked client name"
        );
        assert!(!json_str.contains("Rune"), "subagent {id} leaked Rune");
    }
}
