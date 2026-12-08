//! Tests for Persistent Main Session + one way to run helpers,
//! Native Hindsight Memory Bank, Cost-Saving Harness Defaults, and
//! Max-2-Per-Area Default Method Pack.

use ergon_rs::{
    execute_tool_full, hindsight_memory, library, run_agent_live, serve_with_gate, system_prompt,
    system_prompt_for_thread, token_economy, Config, Person, SharedStore, Store, ToolCtx,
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

/// A chat an agent opened with the retired `spawn_sub_session` tool (it has a role and a scope), as older boxes stored it.
fn old_helper_chat() -> Value {
    json!({
        "id": "t-old-helper", "title": "Invoice Audit", "kind": "sub_chat", "parent_session_id": "main", "rank": "scout",
        "status": "active", "summary": "", "scope": "Check Q4 invoice PDFs",
        "messages": [{ "role": "user", "content": "Verify totals across Q4 PDFs" }, { "role": "assistant", "content": "All 12 totals match $48,200.00" }],
    })
}

#[test]
fn helpers_have_one_way_and_chats_from_the_old_way_still_open() {
    let env = TestEnv::new("sessions-board");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let person = Person { id: "alice".to_string(), name: "Alice".to_string(), role: "pm".to_string() };
    let p_cfg = env.cfg.person_config(&person);
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx { library: lib, root_data_dir: env.cfg.data_dir.clone(), person_id: "alice".to_string() };

    // Store::load auto-provisions "main" at index 0; a person's own chat is a sub_chat under it.
    let mut store = Store::load(&p_cfg.data_dir.join("threads.json"));
    assert_eq!((store.threads[0].id.as_str(), store.threads[0].kind.as_str(), store.threads[0].title.as_str()), ("main", "main", "Main Teammate"));
    let own_chat = store.create_thread();
    assert_eq!(store.threads.iter().find(|t| t.id == own_chat).unwrap().kind, "sub_chat");

    // The agent has delegate (one helper) and swarm (several side by side), and none of the five sub-session tools.
    let main_prompt = system_prompt_for_thread(&p_cfg, &[], "main", Some("Check invoices"));
    for kept in ["- delegate ", "- swarm ", "- swarm_wait ", "- read_board ", "- post_message "] {
        assert!(main_prompt.contains(kept), "{kept} must stay in the prompt");
    }
    for retired in ["spawn_sub_session", "list_sub_sessions", "send_to_sub_session", "post_session_board", "read_session_board", "MAIN SESSION COORDINATION"] {
        assert!(!main_prompt.contains(retired), "{retired} must be gone from the prompt");
        assert!(execute_tool_full(&p_cfg, &ctx, retired, &json!({ "title": "x", "text": "x", "message": "x", "session_id": "x" })).is_err(), "{retired} must no longer run");
    }

    // An older helper chat still loads with its messages, and its prompt is a normal chat's: full tools, no report-to-main rule.
    std::fs::write(p_cfg.data_dir.join("threads.json"), json!({ "threads": [old_helper_chat()] }).to_string()).unwrap();
    let store = Store::load(&p_cfg.data_dir.join("threads.json"));
    let old = store.threads.iter().find(|t| t.id == "t-old-helper").expect("the old chat is still listed");
    assert_eq!((old.title.as_str(), old.scope.as_str(), old.messages.len()), ("Invoice Audit", "Check Q4 invoice PDFs", 2));
    let old_prompt = system_prompt_for_thread(&p_cfg, &[], "t-old-helper", Some("Verify totals"));
    assert!(old_prompt.contains("write_file") && old_prompt.contains("memory_recall") && old_prompt.contains("- swarm "));
    assert!(!old_prompt.contains("MANAGED SUB-CHAT IDENTITY") && !old_prompt.contains("post_session_board"));

    // Over HTTP: the old chat opens and is listed, and the retired session routes are gone.
    let admin_cfg = env.cfg.person_config(&Person { id: "admin".to_string(), name: "Admin".to_string(), role: "admin".to_string() });
    admin_cfg.ensure_dirs().unwrap();
    std::fs::write(admin_cfg.data_dir.join("threads.json"), json!({ "threads": [old_helper_chat()] }).to_string()).unwrap();
    let addr = spawn_server(env.cfg.clone());
    let setup = http_req(addr, "POST", "/api/auth/setup", None, Some(json!({ "username": "admin", "password": "AdminPassword123!", "display_name": "Admin" })));
    assert_eq!(setup.status, 201);
    let cookie = setup.session_cookie().unwrap();
    let opened = http_req(addr, "GET", "/api/threads/t-old-helper", Some(&cookie), None);
    assert_eq!(opened.status, 200, "{}", opened.body);
    assert_eq!(opened.json()["messages"].as_array().unwrap().len(), 2);
    let listed = http_req(addr, "GET", "/api/threads", Some(&cookie), None).json();
    assert!(listed["threads"].as_array().unwrap().iter().any(|t| t["id"] == "t-old-helper"));
    for (method, path) in [("GET", "/api/sessions/overview"), ("GET", "/api/sessions/board"), ("POST", "/api/sessions/sub"), ("POST", "/api/sessions/board")] {
        assert_eq!(http_req(addr, method, path, Some(&cookie), Some(json!({}))).status, 404, "{method} {path}");
    }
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
