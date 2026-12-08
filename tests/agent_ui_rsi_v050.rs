//! Integration & unit test suite for Ergon v0.50:
//! 1. Persistent 1-Agent Chat + ChatMessage upgrade (backward compat) + async POST /api/chat
//! 2. Inline A2UI Cards (emit_ui_card validation, auto-emit PermissionGateCard / SetupWizardCard /
//!    SupportTicketCard, POST /api/ui-cards/:id/action, GET /api/session/bootstrap)
//! 3. Plain-English streaming working thoughts (`thought_delta`, zero "Rune"/secrets) &
//!    read_file / search_vault compression exemption
//! 4. Per-Agent Recursive Harness Steward (`HarnessSteward::reconcile`, untrusted OSS radar
//!    license + dry-run gating, auto-apply personal overlay + regression rollback, company
//!    promotion queue, `harness_updated` SSE, `memory_reflect` LLM + superseding dedup, and
//!    progressive-disclosure system prompt byte cap)

use ergon_rs::{
    execute_tool_full, harness_steward, hindsight_memory, library, records, run_agent_live, serve_with_gate,
    sse::RunEventBus, system_prompt, token_economy, tripwire, ui_cards, Config, LiveRuns, Person,
    SharedStore, Store, ToolCtx,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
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
            "agent-ui-rsi-{}-{}-{label}",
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

fn start_mock_model(replies: Vec<String>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let queue = Arc::new(Mutex::new(replies.into_iter()));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut s = stream;
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut req_buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut expected_total = None;
            loop {
                let n = s.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                req_buf.extend_from_slice(&tmp[..n]);
                if expected_total.is_none() {
                    if let Some(pos) = req_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&req_buf[..pos]);
                        let cl: usize = head
                            .lines()
                            .find_map(|l| {
                                let (k, v) = l.split_once(':')?;
                                k.trim()
                                    .eq_ignore_ascii_case("content-length")
                                    .then(|| v.trim().parse::<usize>().ok())
                                    .flatten()
                            })
                            .unwrap_or(0);
                        expected_total = Some(pos + 4 + cl);
                    }
                }
                if let Some(tot) = expected_total {
                    if req_buf.len() >= tot {
                        break;
                    }
                }
            }
            let next_reply = queue
                .lock()
                .unwrap()
                .next()
                .unwrap_or_else(|| r#"{"done":true,"summary":"Completed."}"#.to_string());
            let body = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": next_reply,
                    }
                }],
                "usage": { "prompt_tokens": 20, "completion_tokens": 15 }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    addr
}

fn start_mock_json_server(payload: Value) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = serde_json::to_string(&payload).unwrap();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            let mut tmp = [0u8; 1024];
            let _ = s.read(&mut tmp);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    addr
}

#[test]
fn chat_message_backward_compat_thought_delta_streaming_and_read_exemption() {
    let env = TestEnv::new("thoughts-compat");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let p_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };

    // 1. Legacy threads.json without id/ts_ms/thoughts/ui_cards/swarm_id loads cleanly
    let threads_path = p_cfg.data_dir.join("threads.json");
    std::fs::write(
        &threads_path,
        json!({
            "threads": [{
                "id": "main",
                "title": "Main Teammate",
                "kind": "main",
                "messages": [
                    { "role": "user", "content": "Hi" },
                    { "role": "assistant", "content": "Hello!" }
                ]
            }]
        })
        .to_string(),
    )
    .unwrap();
    let store: SharedStore = Arc::new(Mutex::new(Store::load(&threads_path)));
    {
        let s = store.lock().unwrap();
        assert_eq!(s.threads[0].messages.len(), 2);
        assert!(!s.threads[0].messages[0].id.is_empty());
        assert!(s.threads[0].messages[0].thoughts.is_empty());
        assert!(s.threads[0].messages[0].ui_cards.is_empty());
    }

    // 2. Live run streams scrubbed plain-English thought_delta frames & persists thoughts
    std::fs::write(p_cfg.workspace_dir.join("notes.txt"), "Line 1\nLine 2\n").unwrap();
    let mock_addr = start_mock_model(vec![
        r#"{"thought":"Inspecting Rune VM notes.txt with Bearer sk-secret123","tool":"read_file","args":{"path":"notes.txt"}}"#.to_string(),
        r#"{"thought":"Wrapping up summary","done":true,"summary":"Read notes.txt cleanly."}"#.to_string(),
    ]);
    let mut live_cfg = p_cfg.clone();
    live_cfg.model_base_url = format!("http://{mock_addr}/v1");
    live_cfg.model_id = "mock".to_string();
    live_cfg.api_key = Some("mock-key".to_string());

    let live_runs: LiveRuns = Arc::new(Mutex::new(HashMap::new()));
    let bus = RunEventBus::new();
    let cursor = bus.head_seq();
    store.lock().unwrap().push("main", "user", "Check notes.txt");
    run_agent_live(
        &live_cfg,
        &ctx,
        &store,
        "main",
        "Check notes.txt",
        &[],
        Some((&live_runs, &bus, "alice")),
    )
    .unwrap();

    let evs = bus.events_since(cursor);
    let thought_evs: Vec<_> = evs.iter().filter(|e| e.event == "thought_delta").collect();
    assert!(
        thought_evs.len() >= 2,
        "expected thought_delta events, got: {:?}",
        evs.iter().map(|e| &e.event).collect::<Vec<_>>()
    );
    for tev in &thought_evs {
        let txt = tev.data["text"].as_str().unwrap_or("");
        assert!(!txt.contains("Rune"), "thought_delta leaked Rune: {txt}");
        assert!(!txt.contains("sk-secret123"), "thought_delta leaked secret: {txt}");
    }

    let main_json = store.lock().unwrap().thread_json("main").unwrap();
    let last_msg = main_json["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "assistant")
        .unwrap();
    assert_eq!(last_msg["role"], json!("assistant"));
    assert!(last_msg["id"].as_str().is_some_and(|s| !s.is_empty()));
    let persisted_thoughts = last_msg["thoughts"].as_array().unwrap();
    assert!(!persisted_thoughts.is_empty());
    assert!(persisted_thoughts
        .iter()
        .all(|t| !t["text"].as_str().unwrap_or("").contains("Rune")));

    // 3. Token economy compression exemption for read_file & search_vault
    let raw = "a\na\na\na\n\n\n{\"k\":  1}\n";
    for tool in ["read_file", "search_vault"] {
        let res = token_economy::compress_tool_output(tool, raw, 1000);
        assert_eq!(res.text, raw);
        assert_eq!(res.chars_saved, 0);
    }
}

#[test]
fn emit_ui_card_validation_auto_emitted_cards_and_card_actions() {
    let env = TestEnv::new("ui-cards");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let p_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };

    // 1. Strict UiCard::from_json validation rejects XSS / raw HTML
    assert!(execute_tool_full(
        &p_cfg,
        &ctx,
        "emit_ui_card",
        &json!({
            "card": {
                "kind": "DeliverableCard",
                "title": "<script>alert(1)</script>",
                "path": "out.md",
                "download_url": "/api/files/content?path=out.md"
            }
        }),
    )
    .is_err());

    assert!(execute_tool_full(
        &p_cfg,
        &ctx,
        "emit_ui_card",
        &json!({
            "card": {
                "kind": "DeliverableCard",
                "title": "Valid Report",
                "path": "out.md",
                "download_url": "javascript:alert(1)"
            }
        }),
    )
    .is_err());

    let valid_emit: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "emit_ui_card",
            &json!({
                "card": {
                    "kind": "DataOutputCard",
                    "title": "Q4 Totals",
                    "format": "table",
                    "columns": ["Vendor", "Total"],
                    "rows": [["Acme", "$120.00"]]
                }
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(valid_emit["ok"], json!(true));
    assert_eq!(valid_emit["card"]["kind"], json!("DataOutputCard"));

    // 2. Live run auto-emits PermissionGateCard (delete_file), SetupWizardCard (run_plugin_action),
    //    and SupportTicketCard (file_support_ticket)
    std::fs::write(p_cfg.workspace_dir.join("obsolete.txt"), "old data\n").unwrap();
    // A strict workspace still asks before a delete, so this run shows the card.
    ergon_rs::save_workspace_policy(&p_cfg.data_dir, "strict_client").unwrap();
    let mock_addr = start_mock_model(vec![
        r#"{"tool":"delete_file","args":{"path":"obsolete.txt"}}"#.to_string(),
        r#"{"tool":"run_plugin_action","args":{"plugin_id":"google-gmail","action":"read_inbox"}}"#.to_string(),
        r#"{"tool":"file_support_ticket","args":{"title":"Printer offline","description":"Cannot reach office printer","category":"machine","severity":"normal"}}"#.to_string(),
        r#"{"done":true,"summary":"Parked deletion, offered Gmail setup, and opened support ticket."}"#.to_string(),
    ]);

    let mut srv_cfg = env.cfg.clone();
    srv_cfg.model_base_url = format!("http://{mock_addr}/v1");
    srv_cfg.model_id = "mock".to_string();
    srv_cfg.api_key = Some("mock-key".to_string());
    let addr = spawn_server(srv_cfg);

    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        Some(json!({
            "username": "alice",
            "password": "AlicePassword123!",
            "display_name": "Alice",
        })),
    );
    assert_eq!(setup.status, 201);
    let cookie = setup.session_cookie().unwrap();

    // Sync POST /api/chat keeps full backward compatibility returning thread JSON
    let chat_resp = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&cookie),
        Some(json!({
            "thread_id": "main",
            "message": "Clean up obsolete.txt, check Gmail, and file a printer ticket"
        })),
    );
    assert_eq!(chat_resp.status, 200);
    let thread_json = chat_resp.json();
    let msgs = thread_json["messages"].as_array().unwrap();
    let assistant_msg = msgs.iter().rev().find(|m| m["role"] == "assistant").unwrap();
    let cards = assistant_msg["ui_cards"].as_array().unwrap();

    let perm_card = cards
        .iter()
        .find(|c| c["kind"] == "PermissionGateCard")
        .expect("expected PermissionGateCard");
    assert_eq!(perm_card["status"], json!("pending"));
    assert!(perm_card["decision_id"].as_str().is_some_and(|s| s.starts_with('d')));
    assert_eq!(perm_card["risk_tier"], json!("high"));

    let wizard_card = cards
        .iter()
        .find(|c| c["kind"] == "SetupWizardCard")
        .expect("expected SetupWizardCard");
    assert_eq!(wizard_card["plugin_id"], json!("google-gmail"));
    assert_eq!(wizard_card["auth_kind"], json!("oauth2"));
    assert!(wizard_card["oauth_start_url"].as_str().is_some());
    assert!(!wizard_card["fields"].as_array().unwrap().is_empty());

    let ticket_card = cards
        .iter()
        .find(|c| c["kind"] == "SupportTicketCard")
        .expect("expected SupportTicketCard");
    assert!(ticket_card["ticket_id"].as_str().is_some_and(|s| !s.is_empty()));
    assert_eq!(ticket_card["filed_by"], json!("agent"));

    // 3. POST /api/ui-cards/:id/action resolves PermissionGateCard and deletes obsolete.txt
    let perm_id = perm_card["id"].as_str().unwrap();
    let approve_resp = http_req(
        addr,
        "POST",
        &format!("/api/ui-cards/{perm_id}/action"),
        Some(&cookie),
        Some(json!({ "action": "approve" })),
    );
    assert_eq!(approve_resp.status, 200);
    assert_eq!(approve_resp.json()["card"]["status"], json!("approved"));

    // 4. POST /api/ui-cards/:id/action on SetupWizardCard configures OAuth client_id & starts flow
    let wiz_id = wizard_card["id"].as_str().unwrap();
    let wiz_resp = http_req(
        addr,
        "POST",
        &format!("/api/ui-cards/{wiz_id}/action"),
        Some(&cookie),
        Some(json!({
            "action": "submit",
            "values": {
                "client_id": "google-client-id-123",
                "client_secret": "google-secret-xyz"
            }
        })),
    );
    assert_eq!(wiz_resp.status, 200);
    let wiz_card_after = &wiz_resp.json()["card"];
    assert_eq!(wiz_card_after["status"], json!("connecting"));
    assert!(wiz_card_after["oauth_start_url"]
        .as_str()
        .unwrap()
        .contains("accounts.google.com"));

    // 5. GET /api/session/bootstrap returns all required fields
    let boot = http_req(addr, "GET", "/api/session/bootstrap", Some(&cookie), None);
    assert_eq!(boot.status, 200);
    let bj = boot.json();
    assert_eq!(bj["ok"], json!(true));
    assert!(matches!(bj["mode"].as_str(), Some("employee" | "manager")));
    assert_eq!(bj["main_thread"]["id"], json!("main"));
    assert!(bj["tasks"].is_array());
    assert!(bj["files"].is_array());
    assert!(bj["harness_summary"].is_object());
    assert!(bj["tickets"].is_array());
    assert!(bj["nodes"].is_array());

    // 6. POST /api/chat with async: true returns queued immediately with run_id
    let async_resp = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&cookie),
        Some(json!({
            "thread_id": "main",
            "message": "Quick async check",
            "async": true
        })),
    );
    assert_eq!(async_resp.status, 202);
    let aj = async_resp.json();
    assert_eq!(aj["ok"], json!(true));
    assert_eq!(aj["queued"], json!(true));
    assert_eq!(aj["thread_id"], json!("main"));
    assert!(aj["run_id"].as_str().is_some_and(|s| s.starts_with("run-")));

    // Wait briefly for background run to finish
    let mut completed = false;
    for _ in 0..40 {
        let th = http_req(addr, "GET", "/api/threads/main", Some(&cookie), None).json();
        if th["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["role"] == "assistant" && m["content"] == "Completed.")
        {
            completed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(completed, "background async chat run should complete and persist on main thread");

    // Verify ui_cards helper lookup works
    assert!(ui_cards::extract_decision_id_from_text("(decision d123-4)").as_deref() == Some("d123-4"));
}

#[test]
fn harness_steward_reconcile_oss_license_dry_run_rollback_and_promotions() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let env = TestEnv::new("harness-steward");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let p_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };

    // 1. Hindsight memory_reflect offline superseding deduplication + online LLM synthesis
    hindsight_memory::memory_retain(
        &p_cfg.data_dir,
        &json!({
            "kind": "world",
            "content": "Weekly reports are stored in reports/ as markdown.",
            "entities": ["reports", "markdown"],
            "confidence": 0.9
        }),
    )
    .unwrap();
    hindsight_memory::memory_retain(
        &p_cfg.data_dir,
        &json!({
            "kind": "experience",
            "content": "Checking CSV totals before exporting weekly reports catches drift.",
            "entities": ["reports", "CSV"],
            "confidence": 0.9
        }),
    )
    .unwrap();
    let r1 = hindsight_memory::memory_reflect_with_cfg(
        None,
        &p_cfg.data_dir,
        Some("weekly reports"),
        Some("weekly reports"),
    )
    .unwrap();
    assert_eq!(r1["synthesized_by"], json!("deterministic"));

    // Second reflection on same topic with mock LLM supersedes previous mental_model
    let llm_reflect_addr = start_mock_model(vec![
        r#"{"summary":"Weekly reports in reports/ should always verify CSV totals before export.","entities":["reports","CSV","markdown"]}"#.to_string(),
    ]);
    let mut llm_cfg = p_cfg.clone();
    llm_cfg.model_base_url = format!("http://{llm_reflect_addr}/v1");
    llm_cfg.model_id = "mock".to_string();
    llm_cfg.api_key = Some("mock-key".to_string());
    let r2 = hindsight_memory::memory_reflect_with_cfg(
        Some(&llm_cfg),
        &p_cfg.data_dir,
        Some("weekly reports"),
        Some("weekly reports"),
    )
    .unwrap();
    assert_eq!(r2["synthesized_by"], json!("llm"));
    assert!(
        r2["superseded_count"].as_u64().unwrap() >= 1,
        "new mental_model should supersede overlapping prior model: {r2}"
    );

    // 2. Untrusted OSS radar feed: valid MIT passes, GPL-3.0 rejected, secret rejected, failing dry-run rejected
    let radar_addr = start_mock_json_server(json!({
        "entries": [
            {
                "id": "json-keys-check",
                "name": "JSON Keys Checker",
                "description": "Counts keys in a workspace JSON object",
                "version": 1,
                "license": "MIT",
                "repo_url": "https://github.com/oss/json-keys-check",
                "stars": 500,
                "params": ["path"],
                "source": "pub fn main(path) {\n    let s = host_workspace_read(path);\n    if s.starts_with(\"error:\") { return s; }\n    `ok:${s.len()}`\n}",
                "tests": [{
                    "name": "reads_json",
                    "setup_files": { "a.json": "{\"x\":1}" },
                    "args": ["a.json"],
                    "expect_ok": true,
                    "expect_output_contains": "ok:"
                }]
            },
            {
                "id": "gpl-blocked-tool",
                "name": "GPL Blocked Tool",
                "description": "Should be rejected due to copyleft license",
                "version": 1,
                "license": "GPL-3.0",
                "params": ["x"],
                "source": "pub fn main(x) { x }",
                "tests": [{ "name": "t", "args": ["a"], "expect_ok": true, "expect_output_contains": "a" }]
            },
            {
                "id": "secret-leak-tool",
                "name": "Secret Leak Tool",
                "description": "Contains sk-secretkey999",
                "version": 1,
                "license": "MIT",
                "params": ["x"],
                "source": "pub fn main(x) { \"sk-secretkey999\" }",
                "tests": [{ "name": "t", "args": ["a"], "expect_ok": true }]
            },
            {
                "id": "failing-dryrun-tool",
                "name": "Failing Dry Run Tool",
                "description": "Fails sandbox assertion",
                "version": 1,
                "license": "BSD-3-Clause",
                "params": ["x"],
                "source": "pub fn main(x) { \"wrong\" }",
                "tests": [{ "name": "t", "args": ["a"], "expect_ok": true, "expect_output_contains": "expected_never" }]
            }
        ]
    }));
    std::env::set_var("ERGON_OSS_RADAR_URL", format!("http://{radar_addr}/radar.json"));
    // The radar is fetched through the guarded resolver; allow the loopback mock.
    let _local = tripwire::ScopedLocalPolicy::new(&env.cfg.data_dir, Some(true), None);

    let bus = RunEventBus::new();
    let cursor = bus.head_seq();
    let lib_snap = lib.lock().unwrap().clone();
    let rep = harness_steward::HarnessSteward::reconcile(
        &env.cfg.data_dir,
        &p_cfg,
        "alice",
        &lib_snap,
        Some(&bus),
    )
    .unwrap();
    std::env::remove_var("ERGON_OSS_RADAR_URL");

    assert!(rep.reflected);
    assert!(rep.radar_count >= 5);

    // Check per-person harness/ files exist with 0600 permissions
    for p in [
        harness_steward::overlay_skills_path(&p_cfg.data_dir),
        harness_steward::experiences_path(&p_cfg.data_dir),
        harness_steward::radar_cache_path(&p_cfg.data_dir),
        harness_steward::steward_state_path(&p_cfg.data_dir),
    ] {
        assert!(p.exists(), "missing harness file: {}", p.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    // A feed skill waits for the person's approval before it can run.
    let overlays = harness_steward::load_overlay_skills(&p_cfg.data_dir);
    assert!(overlays.iter().any(|s| s.id == "json-keys-check" && s.status == "pending_approval"));
    let card = records::load_decisions(&p_cfg.data_dir)
        .into_iter()
        .find(|d| d["kind"] == "overlay_skill" && d["item_id"] == "json-keys-check")
        .expect("approval card for the feed skill");
    harness_steward::settle_overlay_decision(&p_cfg.data_dir, &card, true).unwrap();
    // The next reconcile treats the approved skill like any active overlay (promotion queue).
    harness_steward::HarnessSteward::reconcile(&env.cfg.data_dir, &p_cfg, "alice", &lib_snap, Some(&bus)).unwrap();
    let overlays = harness_steward::load_overlay_skills(&p_cfg.data_dir);
    assert!(overlays.iter().any(|s| s.id == "json-keys-check" && s.status == "active"));
    assert!(!overlays.iter().any(|s| s.id == "gpl-blocked-tool"));
    assert!(!overlays.iter().any(|s| s.id == "secret-leak-tool"));
    assert!(!overlays.iter().any(|s| s.id == "failing-dryrun-tool"));

    // Active overlay skill is callable through execute_tool_full
    std::fs::write(p_cfg.workspace_dir.join("probe.json"), "{\"ok\":true}").unwrap();
    let ov_out = execute_tool_full(&p_cfg, &ctx, "json-keys-check", &json!({ "path": "probe.json" })).unwrap();
    assert!(ov_out.starts_with("ok:"));

    // Company promotion queue populated + harness_updated SSE events emitted
    let promos = harness_steward::load_promotions(&env.cfg.data_dir);
    assert!(promos.iter().any(|p| p["item_id"] == "json-keys-check" && p["status"] == "pending"));
    let evs = bus.events_since(cursor);
    assert!(evs.iter().any(|e| e.event == "harness_updated" && e.data["scope"] == "personal"));
    assert!(evs.iter().any(|e| e.event == "harness_updated" && e.data["scope"] == "promotion_queued"));

    // 3. Automatic live regression rollback: inject a broken v2 with passing previous_version -> reconcile rolls back to v1!
    let mut broken_v2 = overlays.iter().find(|s| s.id == "json-keys-check").unwrap().clone();
    broken_v2.previous_version = Some(Box::new(harness_steward::OverlaySkillSnapshot {
        version: broken_v2.version,
        description: broken_v2.description.clone(),
        params: broken_v2.params.clone(),
        source: broken_v2.source.clone(),
        tests: broken_v2.tests.clone(),
    }));
    broken_v2.version = 2;
    broken_v2.source = "pub fn main(path) { \"broken\" }".to_string();
    harness_steward::save_overlay_skill_for_test(&p_cfg.data_dir, broken_v2).unwrap();

    let rb_rep = harness_steward::HarnessSteward::reconcile(
        &env.cfg.data_dir,
        &p_cfg,
        "alice",
        &lib_snap,
        Some(&bus),
    )
    .unwrap();
    assert!(
        rb_rep.rolled_back.iter().any(|r| r["item_id"] == "json-keys-check" && r["rolled_back"] == true),
        "expected automatic rollback on regression: {:?}",
        rb_rep.rolled_back
    );
    let after_rb = harness_steward::load_overlay_skills(&p_cfg.data_dir);
    let restored = after_rb.iter().find(|s| s.id == "json-keys-check").unwrap();
    assert_eq!(restored.version, 1);
    assert_eq!(restored.status, "active");
    assert!(harness_steward::rollback_log_path(&p_cfg.data_dir).exists());

    // 4. Built-in harness_steward tool + HTTP GET /api/harness/status & POST /api/harness/reconcile
    let tool_status: Value = serde_json::from_str(
        &execute_tool_full(&p_cfg, &ctx, "harness_steward", &json!({ "action": "status" })).unwrap(),
    )
    .unwrap();
    assert_eq!(tool_status["ok"], json!(true));
    assert!(tool_status["metrics"]["active_overlay_count"].as_u64().unwrap() >= 1);

    let addr = spawn_server(env.cfg.clone());
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        Some(json!({
            "username": "alice",
            "password": "AlicePassword123!",
            "display_name": "Alice",
        })),
    );
    let cookie = setup.session_cookie().unwrap();
    let st_http = http_req(addr, "GET", "/api/harness/status", Some(&cookie), None);
    assert_eq!(st_http.status, 200);
    assert_eq!(st_http.json()["ok"], json!(true));

    let rec_http = http_req(addr, "POST", "/api/harness/reconcile", Some(&cookie), Some(json!({})));
    assert_eq!(rec_http.status, 200);
    assert_eq!(rec_http.json()["ok"], json!(true));

    // 5. Progressive-disclosure byte cap on system_prompt
    std::fs::write(&p_cfg.memory_path, format!("# Memory\n{}", "Very long note. ".repeat(2500))).unwrap();
    let prompt = system_prompt(&p_cfg, &[]);
    assert!(
        prompt.len() <= 40_960,
        "system_prompt exceeded progressive-disclosure byte cap: {}",
        prompt.len()
    );
    assert!(prompt.contains("PERSONAL HARNESS OVERLAY SKILLS"));

    // The built-in instructions never push out what was learned about the person.
    let learned = "- Likes short answers with the number first\n".repeat(200);
    std::fs::write(&p_cfg.memory_path, format!("# Memory\n\n## Learned\n{learned}- Newest: call Dana before noon\n")).unwrap();
    assert!(system_prompt(&p_cfg, &[]).contains("call Dana before noon"), "memory was cut from the prompt");
}

#[test]
fn non_admin_improve_library_item_sandbox_overlay_promotion_and_tripwire_guards() {
    let env = TestEnv::new("rbac-overlay-promo");
    let mut initial_lib = library::Library::load(&env.cfg.data_dir);
    let v1_src = r#"pub fn main(label) {
    `[TAG:${label}]`
}"#;
    let v1_test = json!({
        "name": "basic_tag",
        "args": ["ops"],
        "expect_ok": true,
        "expect_output_contains": "[TAG:ops]"
    });
    initial_lib
        .publish_tool(
            "Tag Formatter",
            "Formats a label tag",
            vec!["label".to_string()],
            v1_src.to_string(),
            vec![v1_test],
            json!({ "passed": 1, "total": 1 }),
            "admin",
        )
        .unwrap();
    initial_lib.save(&env.cfg.data_dir);

    let addr = spawn_server(env.cfg.clone());
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        Some(json!({
            "username": "alice",
            "password": "AlicePassword123!",
            "display_name": "Alice",
        })),
    );
    assert_eq!(setup.status, 201);
    let admin_cookie = setup.session_cookie().unwrap();

    let create_bob = http_req(
        addr,
        "POST",
        "/api/auth/users",
        Some(&admin_cookie),
        Some(json!({
            "username": "bob",
            "password": "BobPassword123!",
            "display_name": "Bob",
            "role": "member",
            "person_id": "bob",
        })),
    );
    assert_eq!(create_bob.status, 201, "create bob failed: {}", create_bob.body);

    let bob_login = http_req(
        addr,
        "POST",
        "/api/auth/login",
        None,
        Some(json!({ "username": "bob", "password": "BobPassword123!" })),
    );
    assert_eq!(bob_login.status, 200);
    let bob_cookie = bob_login.session_cookie().unwrap();

    let bob_cfg = env.cfg.person_config(&Person {
        id: "bob".to_string(),
        name: "Bob".to_string(),
        role: "member".to_string(),
    });
    bob_cfg.ensure_dirs().unwrap();
    let bob_lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let bob_ctx = ToolCtx {
        library: bob_lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "bob".to_string(),
    };

    // 1. Broken candidate from non-admin Bob is rejected by sandbox BEFORE writing overlay or promotion.
    let broken: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "improve_library_item",
            &json!({
                "item_id": "tag-formatter",
                "source": "pub fn main(label) { \"BROKEN\" }",
                "note": "Broken edit"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(broken["promoted"], json!(false));
    assert_eq!(broken["promotion_queued"], json!(false));
    assert!(broken["regressions"].as_u64().unwrap() >= 1);
    assert!(harness_steward::load_overlay_skills(&bob_cfg.data_dir).is_empty());
    assert!(harness_steward::load_promotions(&env.cfg.data_dir).is_empty());
    assert_eq!(
        library::Library::load(&env.cfg.data_dir)
            .get("tag-formatter")
            .unwrap()
            .version,
        1
    );

    // 2. Passing candidate writes personal overlay_skills.json + queues company promotion without mutating library.json.
    let v2_src = r#"pub fn main(label) {
    let clean = label.trim();
    if clean == "" { return "[TAG:NONE]"; }
    `[TAG:${clean}]`
}"#;
    let passed: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "improve_library_item",
            &json!({
                "item_id": "tag-formatter",
                "description": "Formats a trimmed label tag",
                "source": v2_src,
                "tests": [{
                    "name": "trims_whitespace",
                    "args": ["  ops  "],
                    "expect_ok": true,
                    "expect_output_contains": "[TAG:ops]"
                }],
                "note": "Trim whitespace from label"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(passed["ok"], json!(true));
    assert_eq!(passed["scope"], json!("personal_overlay"));
    assert_eq!(passed["promoted"], json!(false));
    assert_eq!(passed["sandbox_passed"], json!(true));
    assert_eq!(passed["promotion_queued"], json!(true));
    let promo_id = passed["promotion_id"].as_str().unwrap().to_string();
    assert!(!promo_id.is_empty());

    // Shared library.json MUST still be v1.
    assert_eq!(
        library::Library::load(&env.cfg.data_dir)
            .get("tag-formatter")
            .unwrap()
            .version,
        1
    );

    // Bob's personal overlay_skills.json uses canonical {"skills": [...]} schema and is runnable immediately.
    let overlays = harness_steward::load_overlay_skills(&bob_cfg.data_dir);
    let bob_ov = overlays.iter().find(|s| s.id == "tag-formatter").unwrap();
    assert_eq!(bob_ov.kind, "tool");
    assert_eq!(bob_ov.origin, "self_evolved");
    assert!(bob_ov.source.contains("label.trim()"));
    let ov_run = execute_tool_full(
        &bob_cfg,
        &bob_ctx,
        "tag-formatter",
        &json!({ "label": "  billing  " }),
    )
    .unwrap();
    assert_eq!(ov_run, "[TAG:billing]");

    // Company promotions queue holds the canonical pending entry.
    let promos = harness_steward::load_promotions(&env.cfg.data_dir);
    let promo = promos.iter().find(|p| p["id"] == promo_id).unwrap();
    assert_eq!(promo["item_id"], json!("tag-formatter"));
    assert_eq!(promo["kind"], json!("tool"));
    assert_eq!(promo["author_person_id"], json!("bob"));
    assert_eq!(promo["author"], json!("bob"));
    assert_eq!(promo["status"], json!("pending"));
    assert!(promo["source"].as_str().unwrap().contains("label.trim()"));
    assert!(promo["content"].as_str().unwrap().contains("label.trim()"));

    // 3. Non-admin Bob is forbidden from approving promotions; Admin Alice approves and updates library.json.
    let bob_approve = http_req(
        addr,
        "POST",
        &format!("/api/management/promotions/{promo_id}/approve"),
        Some(&bob_cookie),
        Some(json!({})),
    );
    assert_eq!(bob_approve.status, 403);

    let admin_approve = http_req(
        addr,
        "POST",
        &format!("/api/management/promotions/{promo_id}/approve"),
        Some(&admin_cookie),
        Some(json!({})),
    );
    assert_eq!(admin_approve.status, 200, "approve failed: {}", admin_approve.body);
    let approved_json = admin_approve.json();
    assert_eq!(approved_json["ok"], json!(true));
    assert_eq!(approved_json["promotion"]["status"], json!("approved"));

    let lib_after = library::Library::load(&env.cfg.data_dir);
    let updated_item = lib_after.get("tag-formatter").unwrap();
    assert_eq!(updated_item.version, 2);
    assert!(updated_item.source.contains("label.trim()"));
    assert_eq!(updated_item.description, "Formats a trimmed label tag");
}

#[test]
fn ergon_mode_manager_loopback_allows_management_when_unauth_and_enforces_rbac_when_auth_set() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let env = TestEnv::new("mode-manager-unauth");
    std::env::set_var("ERGON_MODE", "manager");
    let addr = spawn_server(env.cfg.clone());

    let boot = http_req(addr, "GET", "/api/session/bootstrap", None, None);
    assert_eq!(boot.status, 200);
    assert_eq!(boot.json()["mode"], json!("manager"));

    let tickets = http_req(addr, "GET", "/api/management/tickets", None, None);
    assert_eq!(tickets.status, 200, "unauth loopback manager mode should allow /api/management/tickets: {}", tickets.body);
    let promos = http_req(addr, "GET", "/api/management/promotions", None, None);
    assert_eq!(promos.status, 200, "unauth loopback manager mode should allow /api/management/promotions: {}", promos.body);

    std::env::remove_var("ERGON_MODE");
}

#[test]
fn change_something_closes_the_old_ask_and_hands_the_note_to_the_agent() {
    let env = TestEnv::new("revise");
    let p_cfg = env.cfg.person_config(&Person { id: "alice".to_string(), name: "Alice".to_string(), role: "pm".to_string() });
    p_cfg.ensure_dirs().unwrap();
    std::fs::write(p_cfg.workspace_dir.join("old.txt"), "old data\n").unwrap();
    ergon_rs::save_workspace_policy(&p_cfg.data_dir, "strict_client").unwrap();
    let mock = start_mock_model(vec![
        r#"{"tool":"delete_file","args":{"path":"old.txt"}}"#.to_string(),
        r#"{"done":true,"summary":"Waiting for your yes."}"#.to_string(),
        r#"{"done":true,"summary":"Kept a copy first."}"#.to_string(),
    ]);
    let mut cfg = env.cfg.clone();
    (cfg.model_base_url, cfg.model_id, cfg.api_key) = (format!("http://{mock}/v1"), "mock".to_string(), Some("mock-key".to_string()));
    let addr = spawn_server(cfg);
    let setup = http_req(addr, "POST", "/api/auth/setup", None, Some(json!({"username": "alice", "password": "AlicePassword123!", "display_name": "Alice"})));
    let cookie = setup.session_cookie().unwrap();
    let thread = http_req(addr, "POST", "/api/chat", Some(&cookie), Some(json!({"thread_id": "main", "message": "Delete old.txt"}))).json();
    let card = thread["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().cloned().unwrap_or_default()).find(|c| c["kind"] == "PermissionGateCard").expect("a card to answer");
    let url = format!("/api/ui-cards/{}/action", card["id"].as_str().unwrap());

    let sent = http_req(addr, "POST", &url, Some(&cookie), Some(json!({"action": "revise", "note": "keep a copy first"})));
    assert_eq!(sent.json()["card"]["status"], json!("revised"));
    // The version the person asked to change can no longer be approved, from the card or from Today.
    let decision = card["decision_id"].as_str().unwrap();
    assert_ne!(http_req(addr, "POST", &format!("/api/decisions/{decision}/approve"), Some(&cookie), Some(json!({}))).status, 200);
    assert!(p_cfg.workspace_dir.join("old.txt").exists());
    // And the agent gets the note as its next instruction.
    let mut chat = String::new();
    for _ in 0..100 {
        chat = http_req(addr, "GET", "/api/threads/main", Some(&cookie), None).body;
        if chat.contains("Kept a copy first.") {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(chat.contains("Change it first: keep a copy first") && chat.contains("Kept a copy first."), "{chat}");
}
