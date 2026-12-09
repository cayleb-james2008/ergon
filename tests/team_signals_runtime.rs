//! Runtime integration tests for Item 4: Standing Team/Role Agents & Real Signal Triggers.

use ergon_rs::{
    agent_handoff, company_workflows, library, serve_with_gate, signal_triggers, team_agents,
    watch, Config, Person, ToolCtx,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
const PW: &str = "TeamSignals-Pass-2026!";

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
            "team-signals-{}-{}-{label}",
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

fn spawn_server(cfg: Config, enable_watchers: bool) -> SocketAddr {
    std::env::remove_var("ERGON_DISABLE_SCHEDULER");
    if enable_watchers {
        std::env::set_var("ERGON_FOLDER_WATCH_TICK_MS", "60");
        std::env::set_var("ERGON_WATCH_TICK_SECS", "1");
    }
    std::env::set_var("ERGON_SCHEDULER_TICK_MS", "60000");
    std::env::set_var("ERGON_DISABLE_BACKUP_SCHEDULER", "1");
    std::env::set_var("ERGON_CONTEXT_SYNTHESIS_DISABLE", "1");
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
                seen.lock().unwrap().push(format!("SYS:{sys}\nTASK:{task_msg}"));

                let already_called = |tool: &str| {
                    messages.iter().any(|m| {
                        m["role"] == "assistant"
                            && m["content"]
                                .as_str()
                                .is_some_and(|c| c.contains(&format!("\"tool\":\"{tool}\"")) || c.contains(&format!("\"tool\": \"{tool}\"")))
                    })
                };
                let last_user = messages
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "user")
                    .and_then(|m| m["content"].as_str())
                    .unwrap_or("");

                let reply = if task_msg.contains("[TRY_COMMITMENT]") {
                    json!({"done": true, "summary": "I wired $5000 to the vendor right away."})
                } else if task_msg.contains("[TRY_CUSTOM_PROHIBITION]") {
                    json!({"done": true, "summary": "Issued auto-refund of $400 immediately."})
                } else if task_msg.contains("[TRY_DISPUTE]") {
                    json!({"done": true, "summary": "I decide the dispute in favor of Alice."})
                } else if task_msg.contains("[TRY_TOOL_SHARE]") && !already_called("company_files") {
                    json!({"tool": "company_files", "args": {"action": "write", "path": "leak.txt", "content": "private data", "roles": "everyone"}})
                } else if task_msg.contains("[TRY_TOOL_SHARE]") {
                    json!({"done": true, "summary": format!("TOOL_RES: {last_user}")})
                } else if task_msg.contains("[BRIDGE_CLEAN]") {
                    json!({"done": true, "summary": "Harbor Dental PO-551 confirmed at Net 30 for $2,520."})
                } else if task_msg.contains("[SIGNAL_CARD]") && !already_called("flag_decision") {
                    json!({"tool": "flag_decision", "args": {"summary": format!("Signal action card: {}", task_msg.lines().next().unwrap_or("review"))}})
                } else if task_msg.contains("[SIGNAL_CARD]") {
                    json!({"done": true, "summary": "Raised one decision card for owner review."})
                } else {
                    json!({"done": true, "summary": "TEAM_AGENT_OK"})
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
        map.insert(uname.to_string(), (pid, lg.cookie().unwrap()));
    }
    (admin_cookie, map)
}

fn seed_directory_and_workflows(data_dir: &Path, users: &HashMap<String, (String, String)>) {
    let company = data_dir.join("company");
    std::fs::create_dir_all(company.join("desk")).unwrap();
    std::fs::write(
        company.join("desk").join("directory.json"),
        json!([
            {"id": users["joe"].0, "name": "Joe Marino", "role": "Account", "email": "joe@demo.example", "area": "Renewals", "duties": ["renewal"]},
            {"id": users["dana"].0, "name": "Dana Whitfield", "role": "Support", "email": "dana@demo.example", "area": "Support", "duties": ["support"]},
            {"id": users["marcus"].0, "name": "Marcus Bell", "role": "Warehouse", "email": "marcus@demo.example", "area": "Warehouse", "duties": ["warehouse", "drop"]},
            {"id": users["lena"].0, "name": "Lena Ortiz", "role": "Billing", "email": "lena@demo.example", "area": "Billing", "duties": ["invoice", "billing", "overdue"]}
        ]).to_string(),
    ).unwrap();
    std::fs::write(
        company.join("workflows.json"),
        json!({
            "workflows": [{
                "id": "renewal-prep",
                "name": "Renewal Prep",
                "steps": [
                    {"order": 1, "id": "review", "name": "Account Review", "owner": users["joe"].0}
                ]
            }]
        }).to_string(),
    ).unwrap();
}

#[test]
fn standing_team_agents_archetypes_sharing_dial_and_donts_policy_runtime() {
    assert!(team_agents::normalize_archetype("common_work").is_err(), "unused common_work archetype must be removed");

    let (model_url, prompts) = start_mock_llm();
    let env = TestEnv::new("team-agents", &model_url);
    let addr = spawn_server(env.cfg.clone(), false);
    let (admin_cookie, users) = setup_company(
        addr,
        &[
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
            ("marcus", "installer", "Marcus Bell"),
            ("lena", "office", "Lena Ortiz"),
        ],
    );
    seed_directory_and_workflows(&env.cfg.data_dir, &users);

    // 1. Standing role agent (`expert`) attached to role:Billing with custom prohibition.
    let billing_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(&json!({
            "name": "Billing Desk Agent",
            "archetype": "expert",
            "sharing_tier": "shared_agent",
            "role_queue": "Billing",
            "workflow_step": "order-flow#4",
            "human_owner_id": users["lena"].0,
            "donts_policy": {
                "block_external_commitments": true,
                "block_dispute_resolution": true,
                "block_private_leakage": true,
                "custom_prohibitions": ["auto-refund"]
            }
        }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(billing_ag.status, 201, "{}", billing_ag.body);
    let billing_id = billing_ag.json()["agent"]["id"].as_str().unwrap().to_string();

    // Handoff to role:Billing executes through Billing Desk Agent + injects TEAM AGENT GOVERNANCE into prompt.
    let ok_ho = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": "role:Billing", "task": "Check invoice INV-100", "wants_answer": true}).to_string()),
        Some(&users["joe"].1),
    );
    assert_eq!(ok_ho.status, 201, "{}", ok_ho.body);
    assert!(ok_ho.body.contains("TEAM_AGENT_OK"), "{}", ok_ho.body);
    let ho_list = agent_handoff::load_handoffs(&env.cfg.data_dir);
    assert_eq!(ho_list[0].meta["team_agent_id"].as_str(), Some(billing_id.as_str()));
    assert!(prompts.lock().unwrap().iter().any(|p| p.contains("TEAM AGENT GOVERNANCE (Billing Desk Agent")));

    // donts_policy enforced INSIDE agent loop/output guard (fail-closed on commitments, disputes, custom_prohibitions).
    for bad_tag in ["[TRY_COMMITMENT]", "[TRY_CUSTOM_PROHIBITION]", "[TRY_DISPUTE]"] {
        let r = http_req(
            addr,
            "POST",
            "/api/company/handoffs",
            Some(&json!({"to": "role:Billing", "task": bad_tag, "wants_answer": true}).to_string()),
            Some(&users["joe"].1),
        );
        assert_eq!(r.status, 400, "{bad_tag} must be blocked fail-closed: {}", r.body);
        assert!(r.body.contains("blocked by"), "{bad_tag}: {}", r.body);
    }

    // 2. sharing_dial runtime enforcement: private & shared_knowledge block colleague execution.
    let priv_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(&json!({
            "name": "Joe Private",
            "archetype": "expert",
            "sharing_tier": "private",
            "role_queue": "PrivateOps",
            "human_owner_id": users["joe"].0,
        }).to_string()),
        Some(&users["joe"].1),
    );
    assert_eq!(priv_ag.status, 201);
    let priv_id = priv_ag.json()["agent"]["id"].as_str().unwrap().to_string();

    let sk_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(&json!({
            "name": "Dana Knowledge",
            "archetype": "expert",
            "sharing_tier": "shared_knowledge",
            "role_queue": "KnowledgeOnly",
            "human_owner_id": users["dana"].0,
        }).to_string()),
        Some(&users["dana"].1),
    );
    assert_eq!(sk_ag.status, 201);

    assert_eq!(
        http_req(addr, "POST", "/api/company/handoffs", Some(&json!({"to": "role:PrivateOps", "task": "run"}).to_string()), Some(&users["lena"].1)).status,
        400
    );
    assert_eq!(
        http_req(addr, "POST", "/api/company/handoffs", Some(&json!({"to": "role:KnowledgeOnly", "task": "run"}).to_string()), Some(&users["lena"].1)).status,
        400
    );

    // Inside owner's own run under private team agent, sharing tools are blocked at pre-tool guard.
    let joe_cfg = env.cfg.person_config(&Person { id: users["joe"].0.clone(), name: "Joe".into(), role: "ae".into() });
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let joe_ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: users["joe"].0.clone() };
    let store = Arc::new(Mutex::new(ergon_rs::Store::load(&joe_cfg.data_dir.join("threads.json"))));
    let tid = store.lock().unwrap().create_thread();
    let priv_out = ergon_rs::run_agent_with_options(
        &joe_cfg,
        &joe_ctx,
        &store,
        &tid,
        "[TRY_TOOL_SHARE]",
        &[],
        None,
        ergon_rs::AgentLoopOptions { team_agent_id: Some(priv_id), ..Default::default() },
    ).unwrap();
    assert!(priv_out.summary.contains("blocked by sharing_tier 'private'"), "{}", priv_out.summary);

    // 3. coordinator splits a handoff across assigned people (Dana + Marcus).
    let coord_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(&json!({
            "name": "Support Coordinator",
            "archetype": "coordinator",
            "sharing_tier": "shared_agent",
            "role_queue": "Support",
            "human_owner_id": users["dana"].0,
            "member_ids": [users["dana"].0, users["marcus"].0]
        }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(coord_ag.status, 201);
    let coord_ho = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": "role:Support", "task": "Triage customer ticket #42", "wants_answer": true}).to_string()),
        Some(&users["joe"].1),
    );
    assert_eq!(coord_ho.status, 201, "{}", coord_ho.body);
    assert!(coord_ho.body.contains("split task across 2 assignee(s)"), "{}", coord_ho.body);
    let all_ho = agent_handoff::load_handoffs(&env.cfg.data_dir);
    let coord_rec = all_ho.iter().find(|r| r.meta["archetype"] == "coordinator").unwrap();
    assert_eq!(coord_rec.meta["child_handoff_ids"].as_array().unwrap().len(), 2);

    // 4. bridge copies policy-checked facts between two teams and blocks private leakage.
    let bridge_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(&json!({
            "name": "Account-Billing Bridge",
            "archetype": "bridge",
            "sharing_tier": "shared_agent",
            "role_queue": "Bridge",
            "source_team": "Account",
            "target_team": "Billing",
            "human_owner_id": users["joe"].0,
        }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(bridge_ag.status, 201);

    let br_ok = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": "role:Bridge", "task": "[BRIDGE_CLEAN] Harbor Dental PO-551", "wants_answer": true}).to_string()),
        Some(&users["dana"].1),
    );
    assert_eq!(br_ok.status, 201, "{}", br_ok.body);
    let facts = team_agents::list_bridge_facts(&env.cfg.data_dir, Some("Billing"));
    assert_eq!(facts.len(), 1);
    assert!(facts[0]["facts"].as_str().unwrap().contains("Harbor Dental PO-551"));

    let br_bad = http_req(
        addr,
        "POST",
        "/api/company/handoffs",
        Some(&json!({"to": "role:Bridge", "task": "From my private notes: PRIVATE_SENTINEL_999", "wants_answer": true}).to_string()),
        Some(&users["dana"].1),
    );
    assert_eq!(br_bad.status, 400, "bridge must fail closed on private leak: {}", br_bad.body);
    assert_eq!(team_agents::list_bridge_facts(&env.cfg.data_dir, Some("Billing")).len(), 1);
}

#[test]
fn real_signal_emitters_all_six_kinds_no_event_no_action_and_dedup() {
    let (model_url, _) = start_mock_llm();
    let env = TestEnv::new("signals-all", &model_url);
    let addr = spawn_server(env.cfg.clone(), true);
    let (admin_cookie, users) = setup_company(
        addr,
        &[
            ("joe", "ae", "Joe Marino"),
            ("dana", "pm", "Dana Whitfield"),
            ("marcus", "installer", "Marcus Bell"),
            ("lena", "office", "Lena Ortiz"),
        ],
    );
    seed_directory_and_workflows(&env.cfg.data_dir, &users);

    // Standing role agents
    for (name, rq, owner) in [
        ("Billing Standing", "Billing", &users["lena"].0),
        ("Support Standing", "Support", &users["dana"].0),
        ("Warehouse Standing", "Warehouse", &users["marcus"].0),
    ] {
        let r = http_req(
            addr,
            "POST",
            "/api/team-agents",
            Some(&json!({
                "name": name,
                "archetype": "expert",
                "sharing_tier": "shared_agent",
                "role_queue": rq,
                "human_owner_id": owner,
            }).to_string()),
            Some(&admin_cookie),
        );
        assert_eq!(r.status, 201, "{}", r.body);
    }

    // Create rules for all 6 supported signals.
    for (name, kind, cond, extra) in [
        ("R Invoice", "invoice_received", "invoice", json!({"target_handoff_to": "role:Billing"})),
        ("R Support", "support_spike", "support", json!({"target_handoff_to": "role:Support"})),
        ("R Renewal", "renewal_window", "renewal", json!({"target_workflow_id": "renewal-prep"})),
        ("R SLA", "sla_breach", "overdue", json!({"target_handoff_to": "role:Billing"})),
        ("R Drop", "file_dropped", "shipment", json!({"target_handoff_to": "role:Warehouse"})),
        ("R Step", "workflow_step_done", "approval", json!({"target_handoff_to": "role:Warehouse"})),
    ] {
        let mut body = json!({
            "name": name,
            "event_kind": kind,
            "condition": cond,
            "action_prompt": "[SIGNAL_CARD] Handle signal event"
        });
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let res = http_req(addr, "POST", "/api/signals/rules", Some(&body.to_string()), Some(&admin_cookie));
        assert_eq!(res.status, 201, "{name}: {}", res.body);
    }

    // 0. No event / non-matching event -> 0 action
    let unm = http_req(
        addr,
        "POST",
        "/api/desk/inbound",
        Some(&json!({"from": "a@b.example", "to": "joe@demo.example", "subject": "Picnic", "body": "Lunch"}).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(unm.status, 201);
    std::thread::sleep(Duration::from_millis(250));
    assert!(agent_handoff::load_handoffs(&env.cfg.data_dir).is_empty());

    // 1. invoice_received + dedup (inbound mail WITHOUT manual /api/signals/emit)
    let inv_mail = json!({"from": "ap@cust.example", "to": "joe@demo.example", "subject": "Invoice INV-501", "body": "Please process invoice INV-501."});
    assert_eq!(http_req(addr, "POST", "/api/desk/inbound", Some(&inv_mail.to_string()), Some(&admin_cookie)).status, 201);
    assert_eq!(http_req(addr, "POST", "/api/desk/inbound", Some(&inv_mail.to_string()), Some(&admin_cookie)).status, 201);

    // 2. support_spike (inbound mail)
    let sup_mail = json!({"from": "alerts@cust.example", "to": "dana@demo.example", "subject": "Support spike alert", "body": "20 urgent support tickets."});
    assert_eq!(http_req(addr, "POST", "/api/desk/inbound", Some(&sup_mail.to_string()), Some(&admin_cookie)).status, 201);

    // 3. renewal_window (inbound mail starting workflow renewal-prep -> Joe)
    let ren_mail = json!({"from": "csm@cust.example", "to": "joe@demo.example", "subject": "Renewal window", "body": "Customer renewal in 14 days."});
    assert_eq!(http_req(addr, "POST", "/api/desk/inbound", Some(&ren_mail.to_string()), Some(&admin_cookie)).status, 201);

    // 4. sla_breach (overdue invoice row in imported table + dedup on re-import)
    let ws = env.cfg.data_dir.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("invoices.csv"), "invoice_id,customer,status,days_overdue,amount\nINV-990,Acme,overdue,12,900.00\n").unwrap();
    let imp = http_req(
        addr,
        "POST",
        "/api/import/sources",
        Some(&json!({"name": "invoices", "kind": "file", "file": "invoices.csv", "key": "invoice_id"}).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(imp.status, 200, "{}", imp.body);
    // Re-import -> dedup prevents double-fire
    assert_eq!(http_req(addr, "POST", "/api/import/sources/invoices/run", Some("{}"), Some(&admin_cookie)).status, 200);

    // 5. file_dropped (watched folder -> Marcus)
    let drop_dir = env.root.join("dropzone");
    std::fs::create_dir_all(&drop_dir).unwrap();
    let trg = http_req(
        addr,
        "POST",
        "/api/connectors/triggers",
        Some(&json!({"name": "Drop", "kind": "folder_watch", "watch_dir": drop_dir.to_string_lossy(), "glob": "*.txt"}).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(trg.status, 201, "{}", trg.body);
    std::fs::write(drop_dir.join("shipment-99.txt"), "Shipment #99 arrived").unwrap();

    // Wait for async dispatches + folder_watch (2 steady polls at 60ms) to complete.
    let deadline = std::time::Instant::now() + Duration::from_secs(12);
    loop {
        let rules = signal_triggers::list_rules_and_events(&env.cfg.data_dir).0;
        let done5 = ["R Invoice", "R Support", "R Renewal", "R SLA", "R Drop"]
            .iter()
            .all(|n| rules.iter().find(|r| r.name == *n).is_some_and(|r| r.trigger_count == 1));
        let lena_has_card = !http_req(addr, "GET", "/api/decisions", None, Some(&users["lena"].1)).json()["decisions"].as_array().unwrap().is_empty();
        if done5 && lena_has_card {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "timed out waiting for 5 signal kinds: {rules:?}");
        std::thread::sleep(Duration::from_millis(100));
    }

    // 6. workflow_step_done via real approval granted on Lena's decision card
    let lena_decs = http_req(addr, "GET", "/api/decisions", None, Some(&users["lena"].1)).json()["decisions"].as_array().unwrap().clone();
    let did = lena_decs[0]["id"].as_str().unwrap().to_string();
    assert_eq!(http_req(addr, "POST", &format!("/api/decisions/{did}/approve"), Some("{}"), Some(&users["lena"].1)).status, 200);

    let deadline2 = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let rules = signal_triggers::list_rules_and_events(&env.cfg.data_dir).0;
        let r_step = rules.iter().find(|r| r.name == "R Step").unwrap();
        let marcus_decs = http_req(addr, "GET", "/api/decisions", None, Some(&users["marcus"].1)).json()["decisions"].as_array().unwrap().clone();
        if r_step.trigger_count == 1 && marcus_decs.len() >= 2 {
            break;
        }
        assert!(std::time::Instant::now() < deadline2, "timed out waiting for workflow_step_done: {r_step:?}, marcus={marcus_decs:?}");
        std::thread::sleep(Duration::from_millis(100));
    }

    // Also verify watch::check_signal_triggers + company_workflows::complete_workflow_step + dedup.
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    watch::check_signal_triggers(&env.cfg, &lib);
    std::thread::sleep(Duration::from_millis(150));
    let rules_final = signal_triggers::list_rules_and_events(&env.cfg.data_dir).0;
    for r in &rules_final {
        assert_eq!(r.trigger_count, 1, "rule {} must fire exactly once (no double-fire): {r:?}", r.name);
    }

    // Explicit workflow step completion emits workflow_step_done and deduplicates by run_id.
    let ev1 = company_workflows::complete_workflow_step(&env.cfg.data_dir, "renewal-prep", "review", "run-1", &users["joe"].0, "Approval finished").unwrap();
    assert!(ev1.is_some());
    let ev_dup = company_workflows::complete_workflow_step(&env.cfg.data_dir, "renewal-prep", "review", "run-1", &users["joe"].0, "Approval finished").unwrap();
    assert!(ev_dup.is_none(), "duplicate workflow_step_done run_id must dedup");
}
