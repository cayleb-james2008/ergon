//! Item 6 Integration Tests: Company Org Structure (`company/org.json`),
//! Team-Scoped Company Memory (`team:<name>`), Team Handoff (`team:<name>`),
//! Manager Escalation (`manager_of(person_id)`), Data-Driven Role Permissions,
//! and 6-Role Upgrade Compatibility.

use ergon_rs::{
    execute_tool_full, library, preset, records, serve_with_gate, system_prompt, Config, Person,
    ToolCtx,
};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
const PW: &str = "Org-Test-Passphrase-2026!";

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
            "company-org-{}-{}-{label}",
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

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl HttpResp {
    fn session_cookie(&self) -> Option<String> {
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

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let bytes = body.unwrap_or("").as_bytes();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n",
        addr.port()
    );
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
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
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

fn setup_admin(addr: SocketAddr) -> (String, String) {
    let r = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(&json!({
            "username": "alice_admin",
            "password": PW,
            "display_name": "Alice Admin",
            "email": "alice@org.example"
        }).to_string()),
        None,
    );
    assert_eq!(r.status, 201, "setup failed: {}", r.body);
    let cookie = r.session_cookie().unwrap();
    let pid = r.json()["user"]["person_id"].as_str().unwrap().to_string();
    (cookie, pid)
}

fn create_and_login(
    addr: SocketAddr,
    admin_cookie: &str,
    username: &str,
    role: &str,
    display_name: &str,
) -> (String, String) {
    let cr = http_req(
        addr,
        "POST",
        "/api/auth/users",
        Some(&json!({
            "username": username,
            "password": PW,
            "role": role,
            "display_name": display_name,
            "email": format!("{username}@org.example")
        }).to_string()),
        Some(admin_cookie),
    );
    assert_eq!(cr.status, 201, "create user {username}: {}", cr.body);
    let pid = cr.json()["user"]["person_id"].as_str().unwrap().to_string();
    let lr = http_req(
        addr,
        "POST",
        "/api/auth/login",
        Some(&json!({ "username": username, "password": PW }).to_string()),
        None,
    );
    assert_eq!(lr.status, 200, "login {username}: {}", lr.body);
    (lr.session_cookie().unwrap(), pid)
}

fn person_cfg(root_cfg: &Config, person_id: &str) -> Config {
    if person_id == "default" {
        root_cfg.clone()
    } else {
        root_cfg.person_config(&Person {
            id: person_id.to_string(),
            name: person_id.to_string(),
            role: String::new(),
        })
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

fn start_mock_llm() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut stream = stream;
                let req_body = read_http_body(&stream);
                let parsed: Value = serde_json::from_str(&req_body).unwrap_or(Value::Null);
                let messages = parsed["messages"].as_array().cloned().unwrap_or_default();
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
                let already_called = |tool: &str| {
                    messages.iter().any(|m| {
                        m["role"] == "assistant"
                            && m["content"].as_str().is_some_and(|c| {
                                c.contains(&format!("\"tool\":\"{tool}\""))
                                    || c.contains(&format!("\"tool\": \"{tool}\""))
                            })
                    })
                };
                let last_tool_result = || -> String {
                    messages
                        .iter()
                        .rev()
                        .find(|m| m["role"] == "user")
                        .and_then(|m| m["content"].as_str())
                        .unwrap_or("")
                        .to_string()
                };

                let reply = if task_msg.contains("[DENIED_POLICY_ESCALATE]") && !already_called("write_company_memory") {
                    json!({
                        "tool": "write_company_memory",
                        "args": {
                            "category": "policy",
                            "scope": "company",
                            "content": "ESCALATED_POLICY_LOCKOUT_RULE"
                        }
                    })
                } else if task_msg.contains("[DENIED_DENY_ESCALATE]") && !already_called("write_company_memory") {
                    json!({
                        "tool": "write_company_memory",
                        "args": {
                            "category": "policy",
                            "scope": "company",
                            "content": "DENIED_POLICY_SHOULD_NOT_LAND"
                        }
                    })
                } else if task_msg.contains("[DENIED_POLICY_ESCALATE]") || task_msg.contains("[DENIED_DENY_ESCALATE]") {
                    json!({"done": true, "summary": format!("HANDLED: {}", last_tool_result())})
                } else if task_msg.contains("[TEAM_HANDOFF_ALPHA]") && !already_called("hand_off") {
                    json!({
                        "tool": "hand_off",
                        "args": {
                            "to": "team:alpha",
                            "task": "[TEAM_ALPHA_LEAD_RUN] Review field checklist.",
                            "attach": ["checklist.txt"],
                            "wants_answer": true
                        }
                    })
                } else if task_msg.contains("[TEAM_ALPHA_LEAD_RUN]") {
                    json!({"done": true, "summary": "ALPHA_TEAM_LEAD_REVIEWED"})
                } else if task_msg.contains("[TEAM_HANDOFF_ALPHA]") {
                    json!({"done": true, "summary": format!("TEAM_HANDOFF_RES: {}", last_tool_result())})
                } else if task_msg.contains("[TEAM_HANDOFF_QUEUE]") && !already_called("hand_off") {
                    json!({
                        "tool": "hand_off",
                        "args": {
                            "to": "team:alpha",
                            "task": "[TEAM_ALPHA_MEMBER_RUN] Dispatch field install.",
                            "wants_answer": true
                        }
                    })
                } else if task_msg.contains("[TEAM_ALPHA_MEMBER_RUN]") {
                    json!({"done": true, "summary": "ALPHA_TEAM_MEMBER_DISPATCHED"})
                } else if task_msg.contains("[TEAM_HANDOFF_QUEUE]") {
                    json!({"done": true, "summary": format!("QUEUE_RES: {}", last_tool_result())})
                } else {
                    json!({"done": true, "summary": "OK"})
                };

                let payload = json!({
                    "id": "chatcmpl-org-mock",
                    "object": "chat.completion",
                    "choices": [{"index": 0, "message": {"role": "assistant", "content": reply.to_string()}, "finish_reason": "stop"}]
                })
                .to_string();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
            });
        }
    });
    format!("http://{addr}/v1")
}

#[test]
fn cross_team_memory_isolation_org_table_and_preset_portability() {
    let env = TestEnv::new("team-mem", "http://127.0.0.1:9/v1");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, alice_pid) = setup_admin(addr);
    let (carol_cookie, carol_pid) = create_and_login(addr, &admin_cookie, "carol_pm", "pm", "Carol PM");
    let (bob_cookie, bob_pid) = create_and_login(addr, &admin_cookie, "bob_inst", "installer", "Bob Installer");
    let (dave_cookie, dave_pid) = create_and_login(addr, &admin_cookie, "dave_pm", "pm", "Dave PM");
    let (eve_cookie, eve_pid) = create_and_login(addr, &admin_cookie, "eve_inst", "installer", "Eve Installer");
    let (frank_cookie, frank_pid) = create_and_login(addr, &admin_cookie, "frank_mem", "member", "Frank Member");

    // Configure teams, reporting lines, and custom role via /api/company/org.
    let org_payload = json!({
        "teams": [
            {
                "id": "alpha",
                "name": "Alpha Field",
                "lead_id": carol_pid,
                "members": [carol_pid, bob_pid]
            },
            {
                "id": "bravo",
                "name": "Bravo Service",
                "lead_id": dave_pid,
                "members": [dave_pid, eve_pid]
            }
        ],
        "reporting": {
            bob_pid.clone(): carol_pid.clone(),
            eve_pid.clone(): dave_pid.clone(),
            carol_pid.clone(): alice_pid.clone(),
            dave_pid.clone(): alice_pid.clone()
        },
        "permissions": {
            "dispatcher": ["manage_clients", "view_invoices", "write_company_memory"]
        }
    });
    let set_org = http_req(
        addr,
        "PUT",
        "/api/company/org",
        Some(&org_payload.to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(set_org.status, 200, "PUT /api/company/org failed: {}", set_org.body);

    // Non-admin cannot overwrite org structure.
    let deny_org = http_req(
        addr,
        "PUT",
        "/api/company/org",
        Some(&org_payload.to_string()),
        Some(&carol_cookie),
    );
    assert_eq!(deny_org.status, 403);

    // Seed private memory.md sentinels that must NEVER leak.
    for (pid, token) in [
        (&alice_pid, "PRIVATE_ALICE_901"),
        (&bob_pid, "PRIVATE_BOB_902"),
        (&carol_pid, "PRIVATE_CAROL_903"),
        (&dave_pid, "PRIVATE_DAVE_904"),
        (&eve_pid, "PRIVATE_EVE_905"),
        (&frank_pid, "PRIVATE_FRANK_906"),
    ] {
        let pcfg = person_cfg(&env.cfg, pid);
        pcfg.ensure_dirs().unwrap();
        std::fs::write(&pcfg.memory_path, format!("# Memory\n- {token}\n")).unwrap();
    }

    // Carol (Alpha lead) writes team:alpha + company note.
    let w_alpha = http_req(
        addr,
        "POST",
        "/api/company/memory",
        Some(&json!({
            "category": "procedure",
            "scope": "team:alpha",
            "content": "ALPHA_SECRET_KEYCODE_114"
        }).to_string()),
        Some(&carol_cookie),
    );
    assert_eq!(w_alpha.status, 201, "carol write team:alpha: {}", w_alpha.body);

    let w_comp = http_req(
        addr,
        "POST",
        "/api/company/memory",
        Some(&json!({
            "category": "policy",
            "scope": "company",
            "content": "COMPANY_SHARED_PPE_POLICY"
        }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(w_comp.status, 201, "admin write company: {}", w_comp.body);

    // Dave (Bravo lead) writes team:bravo note.
    let w_bravo = http_req(
        addr,
        "POST",
        "/api/company/memory",
        Some(&json!({
            "category": "procedure",
            "scope": "team:bravo",
            "content": "BRAVO_SECRET_ROUTE_229"
        }).to_string()),
        Some(&dave_cookie),
    );
    assert_eq!(w_bravo.status, 201, "dave write team:bravo: {}", w_bravo.body);

    // Carol cannot write into team:bravo (non-member!).
    let w_cross = http_req(
        addr,
        "POST",
        "/api/company/memory",
        Some(&json!({
            "category": "fact",
            "scope": "team:bravo",
            "content": "Cross-team write attempt"
        }).to_string()),
        Some(&carol_cookie),
    );
    assert_eq!(w_cross.status, 403, "cross-team write must be 403: {}", w_cross.body);

    // Visibility matrix: strict membership enforcement; non-members see 0 team:<other> rows!
    // Alpha members (Carol, Bob) see company + team:alpha ONLY, zero team:bravo.
    for (label, cookie) in [("carol", &carol_cookie), ("bob", &bob_cookie)] {
        let m = http_req(addr, "GET", "/api/company/memory", None, Some(cookie));
        assert_eq!(m.status, 200);
        assert!(m.body.contains("ALPHA_SECRET_KEYCODE_114"), "{label} missing team:alpha: {}", m.body);
        assert!(m.body.contains("COMPANY_SHARED_PPE_POLICY"), "{label} missing company: {}", m.body);
        assert!(!m.body.contains("BRAVO_SECRET_ROUTE_229"), "{label} leaked team:bravo: {}", m.body);
        assert!(!m.body.contains("PRIVATE_"), "{label} leaked private memory: {}", m.body);
    }

    // Bravo members (Dave, Eve) see company + team:bravo ONLY, zero team:alpha.
    for (label, cookie) in [("dave", &dave_cookie), ("eve", &eve_cookie)] {
        let m = http_req(addr, "GET", "/api/company/memory", None, Some(cookie));
        assert_eq!(m.status, 200);
        assert!(m.body.contains("BRAVO_SECRET_ROUTE_229"), "{label} missing team:bravo: {}", m.body);
        assert!(m.body.contains("COMPANY_SHARED_PPE_POLICY"), "{label} missing company: {}", m.body);
        assert!(!m.body.contains("ALPHA_SECRET_KEYCODE_114"), "{label} leaked team:alpha: {}", m.body);
    }

    // Non-members (Frank member, Alice admin not in either team) see 0 team:alpha and 0 team:bravo rows.
    for (label, cookie) in [("frank", &frank_cookie), ("alice_admin", &admin_cookie)] {
        let m = http_req(addr, "GET", "/api/company/memory", None, Some(cookie));
        assert_eq!(m.status, 200);
        assert!(m.body.contains("COMPANY_SHARED_PPE_POLICY"), "{label} missing company: {}", m.body);
        assert!(!m.body.contains("ALPHA_SECRET_KEYCODE_114"), "{label} leaked team:alpha: {}", m.body);
        assert!(!m.body.contains("BRAVO_SECRET_ROUTE_229"), "{label} leaked team:bravo: {}", m.body);
    }

    // Verify system_prompt isolation & tool-level isolation too.
    let bob_prompt = system_prompt(&person_cfg(&env.cfg, &bob_pid), &[]);
    assert!(bob_prompt.contains("ALPHA_SECRET_KEYCODE_114"));
    assert!(!bob_prompt.contains("BRAVO_SECRET_ROUTE_229"));
    assert!(!bob_prompt.contains("PRIVATE_EVE_905"));

    let eve_prompt = system_prompt(&person_cfg(&env.cfg, &eve_pid), &[]);
    assert!(eve_prompt.contains("BRAVO_SECRET_ROUTE_229"));
    assert!(!eve_prompt.contains("ALPHA_SECRET_KEYCODE_114"));
    assert!(!eve_prompt.contains("PRIVATE_BOB_902"));

    // Verify query_company_db "memory" and "org" tables via HTTP and tool.
    let eve_db_mem = http_req(addr, "GET", "/api/company/db?table=memory", None, Some(&eve_cookie));
    assert_eq!(eve_db_mem.status, 200);
    assert!(eve_db_mem.body.contains("BRAVO_SECRET_ROUTE_229"));
    assert!(!eve_db_mem.body.contains("ALPHA_SECRET_KEYCODE_114"));

    let org_db = http_req(addr, "GET", "/api/company/db?table=org", None, Some(&bob_cookie));
    assert_eq!(org_db.status, 200, "org table query failed: {}", org_db.body);
    let org_j = org_db.json();
    assert_eq!(org_j["table"], "org");
    assert!(org_db.body.contains("Alpha Field"));
    assert!(org_db.body.contains("dispatcher"));

    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let bob_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: bob_pid.clone(),
    };
    let tool_org = execute_tool_full(
        &person_cfg(&env.cfg, &bob_pid),
        &bob_ctx,
        "query_company_db",
        &json!({ "table": "org" }),
    )
    .unwrap();
    assert!(tool_org.contains("Alpha Field"));

    // Custom role ("dispatcher") defined in company/org.json permissions works end-to-end!
    let (disp_cookie, disp_pid) =
        create_and_login(addr, &admin_cookie, "pat_disp", "dispatcher", "Pat Dispatcher");
    let disp_client = http_req(
        addr,
        "POST",
        "/api/clients",
        Some(&json!({ "id": "north", "name": "North Co" }).to_string()),
        Some(&disp_cookie),
    );
    assert_eq!(disp_client.status, 201, "custom dispatcher role can manage_clients: {}", disp_client.body);
    let disp_inv_view = http_req(addr, "GET", "/api/invoices", None, Some(&disp_cookie));
    assert_eq!(disp_inv_view.status, 200, "custom dispatcher role can view_invoices");
    let disp_inv_gen = http_req(
        addr,
        "POST",
        "/api/invoices/generate",
        Some(&json!({ "client_id": "north" }).to_string()),
        Some(&disp_cookie),
    );
    assert_eq!(disp_inv_gen.status, 403, "dispatcher lacks manage_invoices");
    assert!(!disp_pid.is_empty());

    // Preset portability: company/org.json is exported and previewed/applied cleanly.
    assert!(preset::PORTABLE.contains(&"company/org.json"));
    let exported = preset::export(&env.cfg.data_dir, "org-export", records::now_millis());
    assert!(
        exported["files"]["company/org.json"].is_object(),
        "company/org.json missing from preset export: {exported}"
    );
    let env2 = TestEnv::new("preset-apply", "http://127.0.0.1:9/v1");
    let plan = preset::apply(&env2.cfg.data_dir, &exported).unwrap();
    assert!(plan.iter().any(|(p, _)| p == "company/org.json"));
    assert!(env2.cfg.data_dir.join("company/org.json").is_file());
}

#[test]
fn team_handoff_and_manager_approval_escalation() {
    let llm_url = start_mock_llm();
    let env = TestEnv::new("handoff-escalate", &llm_url);
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, alice_pid) = setup_admin(addr);
    let (carol_cookie, carol_pid) = create_and_login(addr, &admin_cookie, "carol_pm", "pm", "Carol PM");
    let (bob_cookie, bob_pid) = create_and_login(addr, &admin_cookie, "bob_inst", "installer", "Bob Installer");
    let (dave_cookie, dave_pid) = create_and_login(addr, &admin_cookie, "dave_pm", "pm", "Dave PM");

    // Set up org: Team alpha (lead: carol_pm, members: [carol_pm, bob_inst]); reporting: bob -> carol -> alice.
    let org_res = http_req(
        addr,
        "PUT",
        "/api/company/org",
        Some(&json!({
            "teams": [
                {
                    "id": "alpha",
                    "name": "Alpha Field",
                    "lead_id": carol_pid,
                    "members": [carol_pid, bob_pid]
                }
            ],
            "reporting": {
                bob_pid.clone(): carol_pid.clone(),
                carol_pid.clone(): alice_pid.clone(),
                dave_pid.clone(): alice_pid.clone()
            }
        }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(org_res.status, 200, "org setup: {}", org_res.body);

    // 1. Team handoff: Dave hands off to "team:alpha" -> routes to team lead Carol!
    let dave_ws = person_cfg(&env.cfg, &dave_pid).workspace_dir;
    std::fs::create_dir_all(&dave_ws).unwrap();
    std::fs::write(dave_ws.join("checklist.txt"), "Breaker check list").unwrap();

    let th_d = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&dave_cookie)).json();
    let tid_d = th_d["id"].as_str().unwrap();
    let chat_ho = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({ "thread_id": tid_d, "message": "[TEAM_HANDOFF_ALPHA] Send to alpha team" }).to_string()),
        Some(&dave_cookie),
    );
    assert_eq!(chat_ho.status, 200, "team handoff chat: {}", chat_ho.body);
    assert!(
        chat_ho.body.contains("ALPHA_TEAM_LEAD_REVIEWED"),
        "expected team lead Carol response: {}",
        chat_ho.body
    );

    // Verify handoff record shows team:alpha -> carol_pid.
    let ho_list = http_req(addr, "GET", "/api/company/handoffs", None, Some(&dave_cookie)).json();
    let ho_arr = ho_list["handoffs"].as_array().unwrap();
    assert!(
        ho_arr.iter().any(|h| h["to_spec"] == "team:alpha" && h["to_person_id"] == carol_pid),
        "handoff should record team:alpha -> carol_pid: {ho_arr:?}"
    );

    // When team lead Carol hands off to "team:alpha", it routes to team queue member Bob (never self-handoff).
    let th_c = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&carol_cookie)).json();
    let tid_c = th_c["id"].as_str().unwrap();
    let chat_q = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({ "thread_id": tid_c, "message": "[TEAM_HANDOFF_QUEUE] Dispatch to alpha queue" }).to_string()),
        Some(&carol_cookie),
    );
    assert_eq!(chat_q.status, 200, "team queue chat: {}", chat_q.body);
    assert!(
        chat_q.body.contains("ALPHA_TEAM_MEMBER_DISPATCHED"),
        "expected team member Bob response: {}",
        chat_q.body
    );

    // 2. Denied employee request escalates to manager_of(bob) = Carol on /phone / Today!
    let th_b = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&bob_cookie)).json();
    let tid_b = th_b["id"].as_str().unwrap();
    let denied_chat = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({
            "thread_id": tid_b,
            "message": "[DENIED_POLICY_ESCALATE] Write company policy ESCALATED_POLICY_LOCKOUT_RULE"
        }).to_string()),
        Some(&bob_cookie),
    );
    assert_eq!(denied_chat.status, 200, "bob chat: {}", denied_chat.body);

    // Before Carol approves: policy MUST NOT be in company memory yet!
    let mem_before = http_req(addr, "GET", "/api/company/memory", None, Some(&admin_cookie));
    assert!(!mem_before.body.contains("ESCALATED_POLICY_LOCKOUT_RULE"));

    // Bob and Dave and Alice (not direct manager) must see 0 escalation cards; Carol MUST see 1 on /api/brief and /api/decisions.
    for (who, cookie) in [("bob", &bob_cookie), ("dave", &dave_cookie), ("alice", &admin_cookie)] {
        let brief = http_req(addr, "GET", "/api/brief", None, Some(cookie)).json();
        let esc_count = brief["pending_decisions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["kind"] == "org_escalation")
            .count();
        assert_eq!(esc_count, 0, "{who} should have 0 escalation cards: {brief}");
    }

    let carol_brief = http_req(addr, "GET", "/api/brief", None, Some(&carol_cookie)).json();
    let esc_cards: Vec<&Value> = carol_brief["pending_decisions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["kind"] == "org_escalation")
        .collect();
    assert_eq!(esc_cards.len(), 1, "carol should have 1 escalation card: {carol_brief}");
    let esc_id = esc_cards[0]["id"].as_str().unwrap().to_string();

    // Carol approves on /phone / Today -> executes under Carol's authority and records in company memory!
    let approve_res = http_req(
        addr,
        "POST",
        &format!("/api/decisions/{esc_id}/approve"),
        Some("{}"),
        Some(&carol_cookie),
    );
    assert_eq!(approve_res.status, 200, "approve escalation: {}", approve_res.body);

    let mem_after = http_req(addr, "GET", "/api/company/memory", None, Some(&admin_cookie));
    assert!(
        mem_after.body.contains("ESCALATED_POLICY_LOCKOUT_RULE"),
        "approved escalation should execute write_company_memory: {}",
        mem_after.body
    );

    // Verify denial path leaves company memory untouched.
    let th_b2 = http_req(addr, "POST", "/api/threads", Some("{}"), Some(&bob_cookie)).json();
    let tid_b2 = th_b2["id"].as_str().unwrap();
    let _ = http_req(
        addr,
        "POST",
        "/api/chat",
        Some(&json!({
            "thread_id": tid_b2,
            "message": "[DENIED_DENY_ESCALATE] Write company policy DENIED_POLICY_SHOULD_NOT_LAND"
        }).to_string()),
        Some(&bob_cookie),
    );
    let carol_brief2 = http_req(addr, "GET", "/api/brief", None, Some(&carol_cookie)).json();
    let esc2 = carol_brief2["pending_decisions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["kind"] == "org_escalation")
        .expect("second escalation card missing on carol brief");
    let esc2_id = esc2["id"].as_str().unwrap();
    let deny_res = http_req(
        addr,
        "POST",
        &format!("/api/decisions/{esc2_id}/deny"),
        Some("{}"),
        Some(&carol_cookie),
    );
    assert_eq!(deny_res.status, 200);
    let mem_final = http_req(addr, "GET", "/api/company/memory", None, Some(&admin_cookie));
    assert!(!mem_final.body.contains("DENIED_POLICY_SHOULD_NOT_LAND"));
}

#[test]
fn existing_box_with_six_roles_upgrades_seamlessly_without_org_json() {
    let env = TestEnv::new("upgrade-6-roles", "http://127.0.0.1:9/v1");
    assert!(!env.cfg.data_dir.join("company/org.json").exists());

    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _) = setup_admin(addr);
    let (pm_cookie, _) = create_and_login(addr, &admin_cookie, "u_pm", "pm", "Pat PM");
    let (ae_cookie, _) = create_and_login(addr, &admin_cookie, "u_ae", "ae", "Alex AE");
    let (office_cookie, _) = create_and_login(addr, &admin_cookie, "u_office", "office", "Olivia Office");
    let (inst_cookie, _) = create_and_login(addr, &admin_cookie, "u_inst", "installer", "Ian Installer");
    let (mem_cookie, _) = create_and_login(addr, &admin_cookie, "u_member", "member", "Mia Member");

    // Verify all 6 roles retain exact pre-org RBAC behavior.
    for (label, cookie, can_client, can_inv_view, can_inv_manage, is_adm) in [
        ("admin", &admin_cookie, true, true, true, true),
        ("pm", &pm_cookie, true, true, false, false),
        ("ae", &ae_cookie, true, true, true, false),
        ("office", &office_cookie, true, true, true, false),
        ("installer", &inst_cookie, false, false, false, false),
        ("member", &mem_cookie, false, false, false, false),
    ] {
        let me = http_req(addr, "GET", "/api/auth/me", None, Some(cookie));
        assert_eq!(me.status, 200);
        assert_eq!(me.json()["user"]["role"], label);

        let c_res = http_req(
            addr,
            "POST",
            "/api/clients",
            Some(&json!({ "id": format!("c-{label}"), "name": format!("Client {label}") }).to_string()),
            Some(cookie),
        );
        assert_eq!(
            c_res.status,
            if can_client { 201 } else { 403 },
            "client manage check for {label}: {}",
            c_res.body
        );

        let iv_res = http_req(addr, "GET", "/api/invoices", None, Some(cookie));
        assert_eq!(
            iv_res.status,
            if can_inv_view { 200 } else { 403 },
            "invoice view check for {label}"
        );

        let im_res = http_req(
            addr,
            "POST",
            "/api/invoices/generate",
            Some(&json!({ "client_id": "c-admin" }).to_string()),
            Some(cookie),
        );
        if !can_inv_manage {
            assert_eq!(im_res.status, 403, "invoice manage must be 403 for {label}");
        } else {
            assert_ne!(im_res.status, 403, "invoice manage should be allowed for {label}");
        }

        let adm_res = http_req(addr, "GET", "/api/config", None, Some(cookie));
        assert_eq!(
            adm_res.status,
            if is_adm { 200 } else { 403 },
            "admin check for {label}"
        );
    }
}
