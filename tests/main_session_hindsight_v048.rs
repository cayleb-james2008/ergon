//! Tests for Persistent Main Session + Managed Sub-Chats/Swarm Board,
//! Native Hindsight Memory Bank, Cost-Saving Harness Defaults, and
//! Max-2-Per-Area Default Method Pack.

use ergon_rs::{
    execute_tool_full, hindsight_memory, library, run_agent_live, serve_with_gate,
    session_manager, system_prompt, system_prompt_for_thread, token_economy, Config, Person,
    SharedStore, Store, ToolCtx,
};
use serde_json::{json, Value};
use std::collections::HashSet;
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
            "main-hindsight-{}-{}-{label}",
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

#[test]
fn persistent_main_session_sub_chats_board_and_prompts() {
    let env = TestEnv::new("sessions-board");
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

    // 1. Store::load auto-provisions "main" at index 0; create_thread creates sub_chat under "main"
    let mut store = Store::load(&p_cfg.data_dir.join("threads.json"));
    assert_eq!(store.threads[0].id, "main");
    assert_eq!(store.threads[0].kind, "main");
    assert_eq!(store.threads[0].title, "Main Teammate");
    let sub_t_id = store.create_thread();
    let sub_t = store.threads.iter().find(|t| t.id == sub_t_id).unwrap();
    assert_eq!(sub_t.kind, "sub_chat");
    assert_eq!(sub_t.parent_session_id.as_deref(), Some("main"));

    // 2. Agent tools: spawn_sub_session, list_sub_sessions, post_session_board, read_session_board, send_to_sub_session
    let spawned: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "spawn_sub_session",
            &json!({
                "title": "Invoice Audit",
                "scope": "Check Q4 invoice PDFs",
                "rank": "scout",
                "task": "Verify totals across Q4 PDFs"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(spawned["ok"], json!(true));
    let sub_id = spawned["id"].as_str().unwrap().to_string();
    assert_eq!(spawned["session"]["kind"], json!("sub_chat"));
    assert_eq!(spawned["session"]["parent_session_id"], json!("main"));
    assert_eq!(spawned["session"]["rank"], json!("scout"));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(session_manager::board_path(&p_cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let posted: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "post_session_board",
            &json!({
                "from_session": sub_id,
                "to_session": "main",
                "rank": "scout",
                "tag": "verified",
                "text": "[verified] All 12 invoice totals match $48,200.00"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(posted["ok"], json!(true));

    let board: Value = serde_json::from_str(
        &execute_tool_full(&p_cfg, &ctx, "read_session_board", &json!({ "since": 0 })).unwrap(),
    )
    .unwrap();
    assert!(board["messages"].as_array().unwrap().len() >= 2);

    let sent: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "send_to_sub_session",
            &json!({
                "session_id": sub_id,
                "message": "Export the verified summary to PDF"
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(sent["ok"], json!(true));

    let listed: Value = serde_json::from_str(
        &execute_tool_full(&p_cfg, &ctx, "list_sub_sessions", &json!({})).unwrap(),
    )
    .unwrap();
    assert_eq!(listed["main_session"]["id"], json!("main"));
    assert!(listed["count"].as_u64().unwrap() >= 2);

    // 3. Prompt differences: main gets sub-chat coordination + board; sub_chat keeps full tools & memory + sub-chat identity
    let main_prompt = system_prompt_for_thread(&p_cfg, &[], "main", Some("Check invoices"));
    assert!(main_prompt.contains("MAIN SESSION COORDINATION"));
    assert!(main_prompt.contains("Invoice Audit"));
    assert!(main_prompt.contains("All 12 invoice totals match"));

    let sub_prompt = system_prompt_for_thread(&p_cfg, &[], &sub_id, Some("Verify totals"));
    assert!(sub_prompt.contains("MANAGED SUB-CHAT IDENTITY"));
    assert!(sub_prompt.contains(&sub_id));
    assert!(sub_prompt.contains("post_session_board"));
    assert!(sub_prompt.contains("write_file"));
    assert!(sub_prompt.contains("memory_recall"));
    let own_chat = ergon_rs::Store::load(&p_cfg.data_dir.join("threads.json")).create_thread();
    let own_prompt = system_prompt_for_thread(&p_cfg, &[], &own_chat, Some("Which orders are late?"));
    assert!(!own_prompt.contains("MANAGED SUB-CHAT IDENTITY"), "a person's own chat must not report to main");

    // 4. HTTP routes: GET /api/sessions/overview, POST /api/sessions/sub, GET/POST /api/sessions/board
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
    let cookie = setup.session_cookie().unwrap();

    let ov = http_req(addr, "GET", "/api/sessions/overview", Some(&cookie), None);
    assert_eq!(ov.status, 200);
    assert_eq!(ov.json()["main_session"]["id"], json!("main"));

    let created_sub = http_req(
        addr,
        "POST",
        "/api/sessions/sub",
        Some(&cookie),
        Some(json!({
            "title": "Vendor Outreach",
            "scope": "Draft email notes",
            "rank": "tactician",
            "task": "Draft vendor follow-up"
        })),
    );
    assert_eq!(created_sub.status, 201);
    assert_eq!(created_sub.json()["session"]["rank"], json!("tactician"));

    let board_post = http_req(
        addr,
        "POST",
        "/api/sessions/board",
        Some(&cookie),
        Some(json!({
            "from_session": created_sub.json()["id"],
            "to_session": "main",
            "tag": "done",
            "text": "Vendor follow-up ready"
        })),
    );
    assert_eq!(board_post.status, 201);

    let board_get = http_req(addr, "GET", "/api/sessions/board?since=0", Some(&cookie), None);
    assert_eq!(board_get.status, 200);
    assert!(!board_get.json()["messages"].as_array().unwrap().is_empty());
}

#[test]
fn hindsight_memory_4_networks_rrf_reflect_secret_rejection_and_subchat_auto_retain() {
    let env = TestEnv::new("hindsight");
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

    // 1. Secret rejection
    assert!(execute_tool_full(
        &p_cfg,
        &ctx,
        "memory_retain",
        &json!({
            "kind": "world",
            "content": "API key is Bearer sk-secret-value-99999"
        }),
    )
    .is_err());

    // 2. Retain across world, experience, opinion (with contradiction revision)
    for payload in [
        json!({
            "kind": "world",
            "content": "Monthly vendor invoices are stored in invoices/ as CSV exports.",
            "entities": ["invoices", "vendors"],
            "confidence": 0.95
        }),
        json!({
            "kind": "experience",
            "content": "Running reconcile_ledger before export_file caught two duplicate invoice numbers.",
            "entities": ["reconcile_ledger", "invoices"],
            "confidence": 0.92
        }),
        json!({
            "kind": "opinion",
            "content": "Alice prefers weekly vendor summaries as Markdown tables.",
            "entities": ["Alice", "vendors"],
            "confidence": 0.8
        }),
        json!({
            "kind": "opinion",
            "content": "Alice now prefers weekly vendor summaries as PDF instead of Markdown tables.",
            "entities": ["Alice", "vendors"],
            "confidence": 0.95
        }),
    ] {
        let out: Value = serde_json::from_str(
            &execute_tool_full(&p_cfg, &ctx, "memory_retain", &payload).unwrap(),
        )
        .unwrap();
        assert_eq!(out["ok"], json!(true));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(hindsight_memory::bank_path(&p_cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // 3. Recall returns active items (latest revised opinion, not superseded one)
    let recalled: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "memory_recall",
            &json!({ "query": "weekly vendor invoice PDF", "top": 5 }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(recalled["ok"], json!(true));
    let items = recalled["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        !items.iter().any(|i| i["content"].as_str().unwrap().contains("as Markdown tables.")),
        "superseded opinion should not outrank revised opinion: {items:?}"
    );

    // 3b. Saying it again is one more proof, not a second memory, and a name keeps the bank's own spelling.
    let first = hindsight_memory::memory_retain(&p_cfg.data_dir, &json!({ "kind": "world", "content": "The Cedar Row board lists jobs by line.", "entities": ["Cedar Row"] })).unwrap();
    let again = hindsight_memory::memory_retain(&p_cfg.data_dir, &json!({ "kind": "world", "content": "The Cedar Row board lists jobs by line", "entities": ["cedar row"] })).unwrap();
    assert_eq!((again.id.as_str(), again.proof_count, again.entities.as_slice()), (first.id.as_str(), 2, &["Cedar Row".to_string()][..]));
    assert_eq!(hindsight_memory::memory_recall(&p_cfg.data_dir, "which board lists jobs by line", Some("world"), 5).len(), 1);

    // 3c. A memory is dated when it happened: what the text says ("last Friday"), or what the agent passes.
    let said = hindsight_memory::memory_retain(&p_cfg.data_dir, &json!({ "kind": "experience", "content": "We delivered the Northwind pallets last Friday." })).unwrap();
    let (s, e) = (said.occurred_start_ms.unwrap(), said.occurred_end_ms.unwrap());
    assert_eq!(e - s, 86_400_000, "one day");
    assert!(e <= said.created_ms, "it happened before it was written down");
    let passed = hindsight_memory::memory_retain(&p_cfg.data_dir, &json!({ "kind": "experience", "content": "Audited the Kessler ledger.", "occurred": "2026-03-01..2026-03-05" })).unwrap();
    assert_eq!(passed.occurred_end_ms.unwrap() - passed.occurred_start_ms.unwrap(), 5 * 86_400_000);
    let found = hindsight_memory::memory_recall(&p_cfg.data_dir, "what did the Kessler audit find in March 2026", None, 5);
    assert_eq!(found.first().map(|i| i.id.as_str()), Some(passed.id.as_str()), "{found:?}");

    // 4. Reflect creates mental_model and injects into both main and sub_chat prompts
    let reflected: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "memory_reflect",
            &json!({ "topic": "vendor invoices", "query": "vendor invoices" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(reflected["ok"], json!(true));
    assert_eq!(reflected["mental_model"]["kind"], json!("mental_model"));
    assert!(reflected["source_count"].as_u64().unwrap() >= 3);

    let main_p = system_prompt_for_thread(&p_cfg, &[], "main", Some("vendor invoices"));
    let sub_p = system_prompt_for_thread(&p_cfg, &[], "t-sub-1", Some("vendor invoices"));
    assert!(main_p.contains("HINDSIGHT MEMORY BANK"));
    assert!(main_p.contains("[mental_model]"));
    assert!(sub_p.contains("HINDSIGHT MEMORY BANK"));
    assert!(sub_p.contains("[mental_model]"));

    // 5. Sub-chat completion auto-retains experience into Hindsight
    let mock_addr = start_mock_model(vec![
        r#"{"done":true,"summary":"Verified all vendor totals and saved PDF."}"#.to_string(),
    ]);
    let mut live_cfg = p_cfg.clone();
    live_cfg.model_base_url = format!("http://{mock_addr}/v1");
    live_cfg.model_id = "mock".to_string();
    live_cfg.api_key = Some("mock-key".to_string());
    let store: SharedStore = Arc::new(Mutex::new(Store::load(&live_cfg.data_dir.join("threads.json"))));
    let sub_tid = store.lock().unwrap().create_thread();
    store.lock().unwrap().push(&sub_tid, "user", "Check vendor totals");
    run_agent_live(&live_cfg, &ctx, &store, &sub_tid, "Check vendor totals", &[], None).unwrap();

    let exp_items = hindsight_memory::memory_recall(&live_cfg.data_dir, "vendor totals PDF", Some("experience"), 10);
    assert!(
        exp_items.iter().any(|i| i.source_session_id == sub_tid && i.content.contains("Verified all vendor totals")),
        "sub-chat completion should auto-retain experience: {exp_items:?}"
    );

    // 6. HTTP endpoints: GET /api/memory/hindsight, POST /retain, POST /reflect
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
    let cookie = setup.session_cookie().unwrap();

    let retain_http = http_req(
        addr,
        "POST",
        "/api/memory/hindsight/retain",
        Some(&cookie),
        Some(json!({
            "kind": "world",
            "content": "Quarterly tax filings close on the 15th.",
            "entities": ["tax", "quarterly"],
            "confidence": 0.9
        })),
    );
    assert_eq!(retain_http.status, 201);

    let reflect_http = http_req(
        addr,
        "POST",
        "/api/memory/hindsight/reflect",
        Some(&cookie),
        Some(json!({ "topic": "quarterly tax" })),
    );
    assert_eq!(reflect_http.status, 200);
    assert_eq!(reflect_http.json()["mental_model"]["kind"], json!("mental_model"));

    let list_http = http_req(
        addr,
        "GET",
        "/api/memory/hindsight?query=quarterly+tax&top=10",
        Some(&cookie),
        None,
    );
    assert_eq!(list_http.status, 200);
    assert!(list_http.json()["counts"]["world"].as_u64().unwrap() >= 1);
    assert!(list_http.json()["counts"]["mental_model"].as_u64().unwrap() >= 1);

    // The brain map asks for everything, including a belief a newer one replaced.
    for text in ["Send the weekly report by email.", "No longer send the weekly report by email, switched to Slack."] {
        let r = http_req(addr, "POST", "/api/memory/hindsight/retain", Some(&cookie), Some(json!({ "kind": "opinion", "content": text, "entities": ["weekly report"] })));
        assert_eq!(r.status, 201);
    }
    let all = http_req(addr, "GET", "/api/memory/hindsight?all=1", Some(&cookie), None).json();
    let replaced = all["items"].as_array().unwrap().iter().filter(|i| i["superseded_by"].is_string()).count();
    assert_eq!(replaced, 1, "the older opinion stays in the history, pointing at what replaced it: {all}");
    let kinds = |k: &str| all["links"].as_array().unwrap().iter().filter(|l| l["kind"] == k).count();
    assert!(kinds("temporal") >= 1 && kinds("semantic") >= 1, "memories made together or worded alike are linked: {}", all["links"]);
    let old_id = all["items"].as_array().unwrap().iter().find(|i| i["superseded_by"].is_string()).unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(http_req(addr, "DELETE", &format!("/api/memory/hindsight/{old_id}"), Some(&cookie), None).status, 200);
    assert_eq!(http_req(addr, "DELETE", &format!("/api/memory/hindsight/{old_id}"), Some(&cookie), None).status, 404);
    let live = http_req(addr, "GET", "/api/memory/hindsight?query=weekly+report&top=10", Some(&cookie), None).json();
    assert!(live["items"].as_array().unwrap().iter().all(|i| i["superseded_by"].is_null()), "normal recall still hides replaced beliefs");
}

#[test]
fn session_read_cache_folding_economy_stats_and_method_pack_invariants() {
    let env = TestEnv::new("economy-methods");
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

    // 1. SessionReadCache unit + live run test
    std::fs::write(p_cfg.workspace_dir.join("notes.txt"), "Line 1: alpha\nLine 2: beta\n".repeat(20)).unwrap();
    let mock_addr = start_mock_model(vec![
        r#"{"tool":"read_file","args":{"path":"notes.txt"}}"#.to_string(),
        r#"{"tool":"read_file","args":{"path":"notes.txt"}}"#.to_string(),
        r#"{"done":true,"summary":"Read notes.txt and verified."}"#.to_string(),
    ]);
    let mut live_cfg = p_cfg.clone();
    live_cfg.model_base_url = format!("http://{mock_addr}/v1");
    live_cfg.model_id = "mock".to_string();
    live_cfg.api_key = Some("mock-key".to_string());
    let store: SharedStore = Arc::new(Mutex::new(Store::load(&live_cfg.data_dir.join("threads.json"))));
    let tid = store.lock().unwrap().create_thread();
    store.lock().unwrap().push(&tid, "user", "Read notes.txt");
    run_agent_live(&live_cfg, &ctx, &store, &tid, "Read notes.txt", &[], None).unwrap();

    let stats = token_economy::economy_stats_json(&live_cfg.data_dir);
    assert!(
        stats["cache_hits"].as_u64().unwrap() >= 1,
        "duplicate read_file should trigger SessionReadCache hit: {stats}"
    );
    assert!(stats["chars_saved"].as_u64().unwrap() > 0);

    // Citation-safe rolling tool output folding preserves [file:L##] citations
    let mut msgs = vec![
        json!({ "role": "system", "content": "sys" }),
        json!({
            "role": "user",
            "content": format!(
                "Tool result for search_vault:\n[notes.txt:L1-L2] important line\n{}",
                "extra filler text ".repeat(60)
            )
        }),
        json!({ "role": "assistant", "content": "ok" }),
        json!({ "role": "user", "content": "recent1" }),
        json!({ "role": "assistant", "content": "recent2" }),
    ];
    let folded = token_economy::compact_history_tool_outputs(&mut msgs, 3, 500);
    assert!(folded > 0);
    assert!(msgs[1]["content"].as_str().unwrap().contains("[notes.txt:L1-L2]"));

    // 2. Method pack invariants: <= 2 per area, 0 duplicate IDs, <= 1400 prompt chars, 0 client-brand/Rune
    let prompt = system_prompt(&p_cfg, &[]);
    assert!(prompt.contains("DEFAULT METHOD PACK"));
    let pack_block = library::render_method_pack_for_prompt();
    assert!(
        pack_block.chars().count() <= 1400,
        "method pack prompt block exceeded 1400 chars: {}",
        pack_block.chars().count()
    );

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
    let cookie = setup.session_cookie().unwrap();

    let econ_resp = http_req(addr, "GET", "/api/economy/stats", Some(&cookie), None);
    assert_eq!(econ_resp.status, 200);
    assert_eq!(econ_resp.json()["ok"], json!(true));
    assert!(econ_resp.json().get("est_tokens_saved").is_some());
    assert!(econ_resp.json().get("cache_hits").is_some());

    let methods_resp = http_req(addr, "GET", "/api/library/methods", Some(&cookie), None);
    assert_eq!(methods_resp.status, 200);
    let mj = methods_resp.json();
    assert_eq!(mj["ok"], json!(true));
    assert_eq!(mj["max_per_area"], json!(2));
    let mut seen_ids = HashSet::new();
    for area in mj["areas"].as_array().unwrap() {
        let methods = area["methods"].as_array().unwrap();
        assert!(
            methods.len() <= 2 && !methods.is_empty(),
            "area {} must have 1..=2 methods",
            area["area"]
        );
        for m in methods {
            let id = m["id"].as_str().unwrap().to_string();
            assert!(seen_ids.insert(id.clone()), "duplicate method id: {id}");
        }
    }
    let raw_m = methods_resp.body.clone();
    assert!(
        !raw_m.contains(concat!("R", "HL"))
            && !raw_m.contains(concat!("Robert", " H. Lord"))
            && !raw_m.contains("Rune")
    );
}
