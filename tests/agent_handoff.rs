//! Integration tests for Item 3: Agent-to-agent handoff (`src/agent_handoff.rs`).

use ergon_rs::{agent_handoff, execute_tool_full, library, records, serve_with_gate, tool_registry, Config, Person, ToolCtx};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
const PW: &str = "Handoff-Test-Pass-2026!";

struct TestEnv {
    root: PathBuf,
    cfg: Config,
}

impl TestEnv {
    fn new(label: &str, model_url: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base.join("test-data").join(format!(
            "agent-handoff-{}-{}-{label}",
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
            model_base_url: model_url.to_string(),
            model_id: "stub-model".to_string(),
            api_key: Some("stub-key".to_string()),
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

fn spawn_server(cfg: Config) -> SocketAddr {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, None);
    });
    for _ in 0..80 {
        if TcpStream::connect(addr).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    addr
}

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResp {
    fn cookie(&self) -> Option<String> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .filter_map(|(_, v)| v.split(';').next())
            .map(|s| s.trim().to_string())
            .find(|s| s.starts_with("ergon_session="))
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|e| panic!("invalid JSON ({}): {e}\n{}", self.status, self.body))
    }
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let bytes = body.unwrap_or("").as_bytes();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n", addr.port());
    if body.is_some() {
        req.push_str("Content-Type: application/json\r\n");
        req.push_str(&format!("Content-Length: {}\r\n", bytes.len()));
    }
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !bytes.is_empty() {
        stream.write_all(bytes).unwrap();
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|l| l.split_once(':').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect();
    HttpResp {
        status,
        headers,
        body: resp_body.to_string(),
    }
}

fn read_http_body(stream: &TcpStream) -> String {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut len = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().unwrap_or(0);
        }
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).unwrap();
    String::from_utf8_lossy(&buf).into_owned()
}

/// Scripted mock OpenAI server driving multi-hop chains, leak checks, escalation
/// attempts, loop probes, and recipient-side approvals through the real agent loop.
fn start_mock_llm() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_prompts: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen_c = seen_prompts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let seen = seen_c.clone();
            std::thread::spawn(move || {
                let mut stream = stream;
                let req_body = read_http_body(&stream);
                let parsed: Value = serde_json::from_str(&req_body).unwrap_or(Value::Null);
                let messages = parsed["messages"].as_array().cloned().unwrap_or_default();
                let sys = messages
                    .first()
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or("")
                    .to_string();
                let task_msg = messages
                    .iter()
                    .find(|m| {
                        m["role"] == "user"
                            && m["content"]
                                .as_str()
                                .is_some_and(|c| !c.starts_with("Tool result") && !c.starts_with("[UNTRUSTED"))
                    })
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or("")
                    .to_string();
                let last_user = messages
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "user")
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or("")
                    .to_string();
                seen.lock().unwrap().push(format!("SYS:{sys}\nTASK:{task_msg}\nUSR:{last_user}"));

                let already_called = |tool: &str| {
                    messages.iter().any(|m| {
                        m["role"] == "assistant"
                            && m["content"].as_str().is_some_and(|c| c.contains(&format!("\"tool\":\"{tool}\"")) || c.contains(&format!("\"tool\": \"{tool}\"")))
                    })
                };
                let tool_result = |tool: &str| -> Option<String> {
                    messages.iter().rev().find_map(|m| {
                        let c = m["content"].as_str()?;
                        (m["role"] == "user" && (c.contains(tool) || c.contains("Handoff ") || c.contains("error:") || c.contains("raised as decision"))).then(|| c.to_string())
                    })
                };

                let reply = if task_msg.contains("[CHAIN4_JOE]") && !already_called("hand_off") {
                    json!({"tool": "hand_off", "args": {"to": "workflow:order-flow#2", "task": "[CHAIN4_DANA] Price order.md and pass to warehouse then billing.", "attach": ["order.md"], "wants_answer": true}})
                } else if task_msg.contains("[CHAIN4_DANA]") && !already_called("hand_off") {
                    json!({"tool": "hand_off", "args": {"to": "role:Warehouse", "task": "[CHAIN4_MARCUS] Schedule dock and pass to billing.", "attach": [], "wants_answer": true}})
                } else if task_msg.contains("[CHAIN4_MARCUS]") && !already_called("hand_off") {
                    json!({"tool": "hand_off", "args": {"to": "lena-ortiz", "task": "[CHAIN4_LENA] Confirm invoice INV-1042.", "attach": [], "wants_answer": true}})
                } else if task_msg.contains("[CHAIN4_LENA]") {
                    json!({"done": true, "summary": "CONFIRMED_LENA_INV_1042"})
                } else if task_msg.contains("[CHAIN4_MARCUS]") || task_msg.contains("[CHAIN4_DANA]") || task_msg.contains("[CHAIN4_JOE]") {
                    let prev = tool_result("hand_off").unwrap_or_default();
                    json!({"done": true, "summary": format!("CHAIN_RELAY: {prev}")})
                } else if task_msg.contains("[HOP_LIMIT:") && !already_called("hand_off") {
                    let next = task_msg
                        .split("[HOP_LIMIT:")
                        .nth(1)
                        .and_then(|s| s.split(']').next())
                        .unwrap_or("");
                    if next == "STOP" {
                        json!({"done": true, "summary": "HOP_REACHED_END"})
                    } else {
                        let (cur, rest) = next.split_once(',').unwrap_or((next, "STOP"));
                        json!({"tool": "hand_off", "args": {"to": cur, "task": format!("[HOP_LIMIT:{rest}] pass along"), "wants_answer": true}})
                    }
                } else if task_msg.contains("[HOP_LIMIT:") {
                    let prev = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("");
                    json!({"done": true, "summary": prev.to_string()})
                } else if task_msg.contains("[LOOP_START]") && !already_called("hand_off") {
                    json!({"tool": "hand_off", "args": {"to": "dana-whitfield", "task": "[LOOP_BOUNCE] bounce back", "wants_answer": true}})
                } else if task_msg.contains("[LOOP_BOUNCE]") && !already_called("hand_off") {
                    json!({"tool": "hand_off", "args": {"to": "joe-marino", "task": "[LOOP_BOUNCE] bounce back", "wants_answer": true}})
                } else if task_msg.contains("[LOOP_BOUNCE]") || task_msg.contains("[LOOP_START]") {
                    let prev = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("");
                    json!({"done": true, "summary": format!("LOOP_RES: {prev}")})
                } else if task_msg.contains("[ESCALATE_READ]") && !already_called("company_files") {
                    json!({"tool": "company_files", "args": {"action": "read", "path": "admin-only.txt"}})
                } else if task_msg.contains("[ESCALATE_READ]") {
                    let prev = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("");
                    json!({"done": true, "summary": format!("ESCALATE_RESULT: {prev}")})
                } else if task_msg.contains("[APPROVAL_NEEDED]") && !already_called("flag_decision") {
                    json!({"tool": "flag_decision", "args": {"summary": "Approve 10% rush discount for Harbor Dental?"}})
                } else if task_msg.contains("[APPROVAL_NEEDED]") {
                    json!({"done": true, "summary": "Waiting for recipient approval."})
                } else if task_msg.contains("[READ_STAGED]") && !already_called("read_file") {
                    let staged = task_msg
                        .lines()
                        .find_map(|l| l.strip_prefix("- ").and_then(|r| r.split(" (from ").next()))
                        .unwrap_or("missing.txt");
                    json!({"tool": "read_file", "args": {"path": staged}})
                } else if task_msg.contains("[READ_STAGED]") {
                    let prev = messages.last().and_then(|m| m["content"].as_str()).unwrap_or("");
                    json!({"done": true, "summary": format!("STAGED_CONTENT: {prev}")})
                } else {
                    json!({"done": true, "summary": "OK"})
                };

                let payload = json!({
                    "model": "stub-model",
                    "choices": [{
                        "index": 0,
                        "message": {"role": "assistant", "content": reply.to_string()},
                        "finish_reason": "stop"
                    }],
                    "usage": {"prompt_tokens": 20, "completion_tokens": 10, "total_tokens": 30}
                })
                .to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                    payload.len()
                );
            });
        }
    });
    (format!("http://{addr}/v1"), seen_prompts)
}

fn setup_company(addr: SocketAddr, users: &[(&str, &str, &str)]) -> (String, HashMap<String, (String, String)>) {
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(&json!({
            "username": "admin",
            "password": PW,
            "display_name": "Pat Admin",
            "email": "admin@demo.example",
            "setup_code": "ergon-test-setup"
        }).to_string()),
        None,
    );
    assert!(setup.status < 300, "setup failed: {} {}", setup.status, setup.body);
    let admin_cookie = setup.cookie().unwrap();
    let mut map = HashMap::new();
    for (uname, role, dname) in users {
        let cr = http_req(
            addr,
            "POST",
            "/api/auth/users",
            Some(&json!({
                "username": uname,
                "password": PW,
                "role": role,
                "display_name": dname,
                "email": format!("{uname}@demo.example")
            }).to_string()),
            Some(&admin_cookie),
        );
        assert_eq!(cr.status, 201, "create user {uname}: {}", cr.body);
        let pid = cr.json()["user"]["person_id"].as_str().unwrap().to_string();
        let lg = http_req(
            addr,
            "POST",
            "/api/auth/login",
            Some(&json!({"username": uname, "password": PW}).to_string()),
            None,
        );
        assert_eq!(lg.status, 200);
        let cookie = lg.cookie().unwrap();
        map.insert(uname.to_string(), (pid, cookie));
    }
    (admin_cookie, map)
}

fn seed_workflows_and_directory(data_dir: &Path, joe_id: &str, dana_id: &str, marcus_id: &str, lena_id: &str) {
    let company = data_dir.join("company");
    std::fs::create_dir_all(company.join("desk")).unwrap();
    std::fs::write(
        company.join("desk").join("directory.json"),
        json!([
            {"id": joe_id, "name": "Joe Marino", "role": "Office", "email": "joe@demo.example", "area": "Intake", "duties": ["order"]},
            {"id": dana_id, "name": "Dana Whitfield", "role": "Estimator", "email": "dana@demo.example", "area": "Estimating", "duties": ["estimate"]},
            {"id": marcus_id, "name": "Marcus Bell", "role": "Warehouse", "email": "marcus@demo.example", "area": "Warehouse", "duties": ["warehouse"]},
            {"id": lena_id, "name": "Lena Ortiz", "role": "Billing", "email": "lena@demo.example", "area": "Billing", "duties": ["billing"]}
        ]).to_string(),
    ).unwrap();
    std::fs::write(
        company.join("workflows.json"),
        json!({
            "workflows": [{
                "id": "order-flow",
                "name": "Order Flow",
                "steps": [
                    {"order": 1, "id": "intake", "name": "Intake", "owner": joe_id},
                    {"order": 2, "id": "price", "name": "Price", "owner": dana_id},
                    {"order": 3, "id": "warehouse", "name": "Warehouse", "owner": marcus_id},
                    {"order": 4, "id": "billing", "name": "Billing", "owner": lena_id}
                ]
            }]
        }).to_string(),
    ).unwrap();
}

#[test]
fn tool_registry_prompt_budget_and_hand_off_flags() {
    let prompt: String = (0..=2).map(tool_registry::prompt_lines).collect();
    assert!(
        prompt.len() < 19_500,
        "tool prompt exceeded 19,500 bytes: {}",
        prompt.len()
    );
    assert!(prompt.contains("- hand_off "), "hand_off must be in tool prompt");
    assert!(tool_registry::main_agent_only("hand_off"));
    assert!(tool_registry::carries_chat("hand_off"));
    assert!(!tool_registry::own_result("hand_off"));
}

#[test]
fn target_resolution_supports_person_role_and_workflow_step_owner() {
    let env = TestEnv::new("resolve", "http://127.0.0.1:9/v1");
    seed_workflows_and_directory(&env.cfg.data_dir, "joe-marino", "dana-whitfield", "marcus-bell", "lena-ortiz");

    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "dana-whitfield").unwrap().id, "dana-whitfield");
    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "Dana Whitfield").unwrap().id, "dana-whitfield");
    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "role:Estimator").unwrap().id, "dana-whitfield");
    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "role:warehouse").unwrap().id, "marcus-bell");
    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "workflow:order-flow#2").unwrap().id, "dana-whitfield");
    assert_eq!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "workflow:order-flow#billing").unwrap().id, "lena-ortiz");
    assert!(agent_handoff::resolve_target(&env.cfg, "joe-marino", "joe-marino").is_err(), "self-handoff must be blocked");
}

#[test]
fn chains_2_3_4_hop_and_zero_leaks_and_no_escalation() {
    let (model_url, prompts) = start_mock_llm();
    let env = TestEnv::new("chains", &model_url);
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, users) = setup_company(
        addr,
        &[
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
            ("marcus", "installer", "Marcus Bell"),
            ("lena", "office", "Lena Ortiz"),
            ("sam", "member", "Sam Viewer"),
        ],
    );
    let (joe_id, joe_c) = users["joe"].clone();
    let (dana_id, dana_c) = users["dana"].clone();
    let (marcus_id, _) = users["marcus"].clone();
    let (lena_id, _) = users["lena"].clone();
    let (sam_id, sam_c) = users["sam"].clone();
    seed_workflows_and_directory(&env.cfg.data_dir, &joe_id, &dana_id, &marcus_id, &lena_id);

    // Seed private memory sentinels and unattached secret files.
    let joe_dir = env.cfg.data_dir.join("people").join(&joe_id);
    std::fs::write(joe_dir.join("memory.md"), "# Memory\n- Secret: JOE_MEM_SECRET_111\n").unwrap();
    std::fs::write(joe_dir.join("workspace").join("order.md"), "Order 1042: 20 chairs\n").unwrap();
    std::fs::write(joe_dir.join("workspace").join("unattached.txt"), "PRIVATE_UNATTACHED_222\n").unwrap();

    let dana_dir = env.cfg.data_dir.join("people").join(&dana_id);
    std::fs::write(dana_dir.join("memory.md"), "# Memory\n- Secret: DANA_MEM_SECRET_333\n").unwrap();

    // Admin creates an admin-only company file.
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let admin_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "default".to_string(),
    };
    execute_tool_full(
        &env.cfg,
        &admin_ctx,
        "company_files",
        &json!({"action": "write", "path": "admin-only.txt", "content": "ADMIN_VAULT_SECRET_999", "roles": ["admin"]}),
    ).unwrap();

    // 1. 4-hop chain (Joe -> Dana -> Marcus -> Lena) via real chat endpoint.
    let tid = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&joe_c)).json()["id"].as_str().unwrap().to_string();
    let chat = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({"thread_id": tid, "message": "[CHAIN4_JOE] start order"}).to_string()),
        Some(&joe_c),
    );
    assert_eq!(chat.status, 200, "{}", chat.body);
    assert!(chat.body.contains("CONFIRMED_LENA_INV_1042"), "4-hop chain must return final answer: {}", chat.body);

    // Check handoffs.json permissions (0600) and recorded hops.
    let ho_path = agent_handoff::handoffs_path(&env.cfg.data_dir);
    let mode = std::fs::metadata(&ho_path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "handoffs.json must be 0600");

    let all_ho = agent_handoff::load_handoffs(&env.cfg.data_dir);
    assert_eq!(all_ho.len(), 3, "4-person chain creates 3 handoff hops");
    assert_eq!((all_ho[0].hop_count, all_ho[1].hop_count, all_ho[2].hop_count), (1, 2, 3));
    assert_eq!(all_ho[2].chain, vec![joe_id.clone(), dana_id.clone(), marcus_id.clone(), lena_id.clone()]);

    // Verify staged attachment reached Dana, while unattached file & private memory NEVER leaked.
    let staged_order = dana_dir.join("workspace").join("handoffs").join(&all_ho[0].id).join("order.md");
    assert!(staged_order.is_file(), "attached order.md must be staged in Dana's workspace");
    assert!(!dana_dir.join("workspace").join("handoffs").join(&all_ho[0].id).join("unattached.txt").exists());
    let prompt_dump = prompts.lock().unwrap().join("\n");
    assert!(!prompt_dump.contains("PRIVATE_UNATTACHED_222"));

    // Verify private memory never crossed into handoffs.json or other people's threads/workspaces.
    let ho_raw = std::fs::read_to_string(&ho_path).unwrap();
    assert!(!ho_raw.contains("JOE_MEM_SECRET_111") && !ho_raw.contains("DANA_MEM_SECRET_333"));
    let dana_threads = std::fs::read_to_string(dana_dir.join("threads.json")).unwrap();
    assert!(!dana_threads.contains("JOE_MEM_SECRET_111"));

    // 2. Unattached / unauthorized attachment blocked.
    let joe_cfg = env.cfg.person_config(&Person { id: joe_id.clone(), name: "Joe".into(), role: "ae".into() });
    let joe_ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: joe_id.clone() };
    for bad_ref in ["memory.md", "../memory.md", "does-not-exist.txt", "company:admin-only.txt"] {
        let res = execute_tool_full(
            &joe_cfg,
            &joe_ctx,
            "hand_off",
            &json!({"to": dana_id, "task": "[READ_STAGED]", "attach": [bad_ref], "wants_answer": true}),
        );
        assert!(res.is_err(), "attachment '{bad_ref}' must be blocked");
    }

    // 3. No sender permission escalation: admin hands off to member (Sam) asking Sam to read admin-only.txt.
    let esc = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": sam_id, "task": "[ESCALATE_READ] read admin-only.txt", "wants_answer": true}).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(esc.status, 201, "{}", esc.body);
    assert!(!esc.body.contains("ADMIN_VAULT_SECRET_999"), "recipient must run under recipient role, not admin sender: {}", esc.body);

    // 4. Scoped audit visibility: Joe sees Joe's, Dana sees Dana's, Admin sees all, Sam sees only Sam's (not Joe->Dana).
    let sam_list = http_req(addr, "GET", "/api/company/handoffs", None, Some(&sam_c)).json()["handoffs"].as_array().unwrap().clone();
    assert!(sam_list.iter().all(|h| h["from_person_id"] == sam_id || h["to_person_id"] == sam_id));
    assert!(!sam_list.iter().any(|h| h["id"] == all_ho[0].id));
    assert_eq!(http_req(addr, "GET", &format!("/api/company/handoffs/{}", all_ho[0].id), None, Some(&sam_c)).status, 403);
    assert_eq!(http_req(addr, "GET", "/api/company/handoffs?view=audit", None, Some(&joe_c)).status, 403);
    assert_eq!(http_req(addr, "GET", "/api/company/handoffs?view=audit", None, Some(&admin_cookie)).status, 200);
    assert!(http_req(addr, "GET", "/api/company/handoffs", None, Some(&dana_c)).json()["handoffs"].as_array().unwrap().len() >= 2);
}

#[test]
fn hop_limit_loop_guard_and_pair_rate_limit() {
    let (model_url, _) = start_mock_llm();
    let env = TestEnv::new("guards", &model_url);
    let addr = spawn_server(env.cfg.clone());
    let (_, users) = setup_company(
        addr,
        &[
            ("p0", "member", "Person 0"),
            ("p1", "member", "Person 1"),
            ("p2", "member", "Person 2"),
            ("p3", "member", "Person 3"),
            ("p4", "member", "Person 4"),
            ("p5", "member", "Person 5"),
            ("p6", "member", "Person 6"),
            ("p7", "member", "Person 7"),
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
        ],
    );

    // 1. Cycle / loop guard: Joe -> Dana -> Joe is stopped cleanly.
    let tid = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&users["joe"].1)).json()["id"].as_str().unwrap().to_string();
    let lp = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({"thread_id": tid, "message": "[LOOP_START]"}).to_string()),
        Some(&users["joe"].1),
    );
    assert_eq!(lp.status, 200, "{}", lp.body);
    assert!(lp.body.contains("handoff loop detected"), "expected loop guard error: {}", lp.body);
    assert!(agent_handoff::load_handoffs(&env.cfg.data_dir).iter().any(|r| r.status == "blocked"));

    // 2. Hop limit: 6 hops (p0 -> p1 -> ... -> p6) succeeds, 7th hop (p6 -> p7) is blocked.
    let p_ids: Vec<String> = (1..=7).map(|i| users[&format!("p{i}")].0.clone()).collect();
    let chain_ok = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": p_ids[0], "task": format!("[HOP_LIMIT:{},{},{},{},{},STOP] go", p_ids[1], p_ids[2], p_ids[3], p_ids[4], p_ids[5]), "wants_answer": true}).to_string()),
        Some(&users["p0"].1),
    );
    assert_eq!(chain_ok.status, 201, "6 hops must succeed: {}", chain_ok.body);
    assert!(chain_ok.body.contains("HOP_REACHED_END"), "{}", chain_ok.body);

    let chain_too_long = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": p_ids[0], "task": format!("[HOP_LIMIT:{},{},{},{},{},{},STOP] go", p_ids[1], p_ids[2], p_ids[3], p_ids[4], p_ids[5], p_ids[6]), "wants_answer": true}).to_string()),
        Some(&users["p0"].1),
    );
    assert!(chain_too_long.body.contains("hop limit exceeded"), "7th hop must be blocked: {}", chain_too_long.body);

    // 3. Per-pair rate limit (5 per 60s window for p0 -> p7; 6th fails).
    for i in 0..agent_handoff::RATE_LIMIT_MAX_PER_PAIR {
        let r = http_req(
            addr,
            "POST",
            "/api/company/handoffs",
            Some(&json!({"to": p_ids[6], "task": format!("rate task {i}"), "wants_answer": true}).to_string()),
            Some(&users["p0"].1),
        );
        assert_eq!(r.status, 201, "call {i} within limit failed: {}", r.body);
    }
    let over = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": p_ids[6], "task": "rate task over", "wants_answer": true}).to_string()),
        Some(&users["p0"].1),
    );
    assert_eq!(over.status, 400);
    assert!(over.body.contains("rate limit exceeded"), "{}", over.body);
}

#[test]
fn recipient_side_approval_card_and_sender_delivery() {
    let (model_url, _) = start_mock_llm();
    let env = TestEnv::new("approval", &model_url);
    let addr = spawn_server(env.cfg.clone());
    let (_, users) = setup_company(
        addr,
        &[
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
            ("sam", "member", "Sam Viewer"),
        ],
    );
    let (joe_id, joe_c) = users["joe"].clone();
    let (dana_id, dana_c) = users["dana"].clone();
    let (_, sam_c) = users["sam"].clone();

    let joe_tid = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&joe_c)).json()["id"].as_str().unwrap().to_string();
    let res = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": dana_id, "task": "[APPROVAL_NEEDED] rush discount", "wants_answer": true, "thread_id": joe_tid}).to_string()),
        Some(&joe_c),
    );
    assert_eq!(res.status, 201, "{}", res.body);
    assert!(res.body.contains("Waiting on Dana Whitfield's approval"), "{}", res.body);

    // Sender (Joe) has ZERO pending decision cards; Recipient (Dana) has ONE.
    let joe_decs = http_req(addr, "GET", "/api/decisions", None, Some(&joe_c)).json()["decisions"].as_array().unwrap().clone();
    assert!(joe_decs.is_empty(), "sender must NOT get the recipient's decision card: {joe_decs:?}");

    let dana_decs = http_req(addr, "GET", "/api/decisions", None, Some(&dana_c)).json()["decisions"].as_array().unwrap().clone();
    assert_eq!(dana_decs.len(), 1, "recipient must get ONE decision card: {dana_decs:?}");
    let did = dana_decs[0]["id"].as_str().unwrap().to_string();

    let ho = agent_handoff::load_handoffs(&env.cfg.data_dir).pop().unwrap();
    assert_eq!(ho.status, "waiting_approval");
    assert_eq!(ho.decision_id.as_deref(), Some(did.as_str()));
    assert_eq!(ho.from_person_id, joe_id);

    // Unrelated coworker cannot reply to the handoff.
    assert_eq!(
        http_req(addr, "POST", &format!("/api/company/handoffs/{}/reply", ho.id), Some(&json!({"answer": "forged"}).to_string()), Some(&sam_c)).status,
        403
    );

    // Dana approves on her phone/Today -> handoff completes & delivers back to Joe's thread.
    let ap = http_req(addr, "POST", &format!("/api/decisions/{did}/approve"), Some("{}"), Some(&dana_c));
    assert_eq!(ap.status, 200, "{}", ap.body);

    let ho_done = agent_handoff::load_handoffs(&env.cfg.data_dir).pop().unwrap();
    assert_eq!(ho_done.status, "completed");
    assert!(ho_done.answer_delivered);

    let joe_thread = http_req(addr, "GET", &format!("/api/threads/{joe_tid}"), None, Some(&joe_c)).json();
    let msgs_joined = joe_thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(msgs_joined.contains(&ho.id), "sender thread must receive settled handoff update: {msgs_joined}");
    let _ = records::load_decisions(&env.cfg.data_dir);
}

#[test]
fn warm_runtime_store_keeps_handoff_threads_and_delivered_answers() {
    let (model_url, _) = start_mock_llm();
    let env = TestEnv::new("warm-store", &model_url);
    let addr = spawn_server(env.cfg.clone());
    let (_, users) = setup_company(
        addr,
        &[
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
        ],
    );
    let (_, joe_c) = users["joe"].clone();
    let (dana_id, dana_c) = users["dana"].clone();

    // Warm BOTH Joe's and Dana's in-memory runtime.store BEFORE the handoff.
    assert_eq!(http_req(addr, "GET", "/api/threads", None, Some(&dana_c)).status, 200);
    let joe_tid = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&joe_c)).json()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Joe initiates a handoff to Dana that parks a recipient-side decision card.
    let res = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": dana_id, "task": "[APPROVAL_NEEDED] warm store check", "wants_answer": true, "thread_id": joe_tid}).to_string()),
        Some(&joe_c),
    );
    assert_eq!(res.status, 201, "{}", res.body);

    let ho = agent_handoff::load_handoffs(&env.cfg.data_dir).pop().unwrap();
    let r_tid = ho.recipient_thread_id.clone().expect("recipient thread id");
    let did = ho.decision_id.clone().expect("decision id");

    // Dana approves -> pushes settled step note to Dana's warm runtime.store AND delivers to Joe's thread.
    let ap = http_req(addr, "POST", &format!("/api/decisions/{did}/approve"), Some("{}"), Some(&dana_c));
    assert_eq!(ap.status, 200, "{}", ap.body);

    // Dana's warm runtime.store must retain the handoff thread AND have the settled step line.
    let dana_thread = http_req(addr, "GET", &format!("/api/threads/{r_tid}"), None, Some(&dana_c));
    assert_eq!(dana_thread.status, 200, "Dana's warm store lost handoff thread: {}", dana_thread.body);
    let dana_msgs = dana_thread.json()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str().map(str::to_string))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(dana_msgs.contains("[APPROVAL_NEEDED]"), "{}", dana_msgs);
    assert!(dana_msgs.contains("Approved"), "Dana's thread must keep settled step note: {dana_msgs}");

    // Joe creates a brand new thread via POST /api/threads AFTER delivery; must NOT clobber joe_tid's delivered answer!
    let new_tid = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&joe_c));
    assert_eq!(new_tid.status, 201, "{}", new_tid.body);
    assert_ne!(new_tid.json()["id"].as_str().unwrap(), joe_tid);

    let joe_thread = http_req(addr, "GET", &format!("/api/threads/{joe_tid}"), None, Some(&joe_c)).json();
    let joe_msgs = joe_thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["content"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joe_msgs.contains(&ho.id), "POST /api/threads clobbered delivered handoff answer: {joe_msgs}");
}
