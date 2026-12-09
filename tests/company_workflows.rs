//! Item 1 Integration Tests: Shared Company Workflows Store, RBAC/Client-Scope Isolation,
//! Company DB, Preset Export/Import, `learn_task` & Notice-and-Build Linkage, and Tool Prompt Budget.

use ergon_rs::{
    company_workflows, execute_tool_full, library, preset, records, serve_with_gate,
    tool_builder, tool_registry, Config, Person, ToolCtx,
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
            "company-workflows-{}-{}-{label}",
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
    body: Option<&str>,
    cookie: Option<&str>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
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
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, resp_body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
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

fn login(addr: SocketAddr, username: &str, password: &str) -> String {
    let r = http_req(
        addr,
        "POST",
        "/api/auth/login",
        Some(&json!({ "username": username, "password": password }).to_string()),
        None,
    );
    assert_eq!(r.status, 200, "login failed for {username}: {}", r.body);
    r.session_cookie().expect("session cookie missing")
}

fn setup_multi_user(addr: SocketAddr) -> (String, String, String) {
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(
            &json!({
                "username": "alice_admin",
                "password": "AdminPassword!123",
                "display_name": "Alice Admin"
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(setup.status, 201, "setup failed: {}", setup.body);
    let admin_cookie = setup.session_cookie().unwrap();

    for (u, role, name) in [
        ("carol_pm", "pm", "Carol PM"),
        ("bob_inst", "installer", "Bob Installer"),
    ] {
        let cr = http_req(
            addr,
            "POST",
            "/api/auth/users",
            Some(
                &json!({
                    "username": u,
                    "password": "UserPassword!123",
                    "role": role,
                    "display_name": name
                })
                .to_string(),
            ),
            Some(&admin_cookie),
        );
        assert_eq!(cr.status, 201, "create user {u}: {}", cr.body);
    }

    let pm_cookie = login(addr, "carol_pm", "UserPassword!123");
    let inst_cookie = login(addr, "bob_inst", "UserPassword!123");
    (admin_cookie, pm_cookie, inst_cookie)
}

fn person_id_for(addr: SocketAddr, cookie: &str) -> String {
    let me = http_req(addr, "GET", "/api/auth/me", None, Some(cookie));
    assert_eq!(me.status, 200);
    me.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn find_person_cfg(root_cfg: &Config, person_id: &str) -> Config {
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

#[test]
fn workflows_crud_client_scope_leak_and_query_company_db() {
    let env = TestEnv::new("rbac-db");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, pm_cookie, inst_cookie) = setup_multi_user(addr);

    let alice_pid = person_id_for(addr, &admin_cookie);
    let carol_pid = person_id_for(addr, &pm_cookie);
    let bob_pid = person_id_for(addr, &inst_cookie);

    // Seed private memory files that must never leak into company workflows.
    let alice_cfg = find_person_cfg(&env.cfg, &alice_pid);
    let bob_cfg = find_person_cfg(&env.cfg, &bob_pid);
    alice_cfg.ensure_dirs().unwrap();
    bob_cfg.ensure_dirs().unwrap();
    std::fs::write(&alice_cfg.memory_path, "# Memory\n- PRIVATE_ALICE_SECRET_111\n").unwrap();
    std::fs::write(&bob_cfg.memory_path, "# Memory\n- PRIVATE_BOB_SECRET_222\n").unwrap();

    // PM creates Acme (owned by Carol); Admin creates Beta (owned by Alice).
    let acme_res = http_req(
        addr,
        "POST",
        "/api/clients",
        Some(&json!({ "id": "acme", "name": "Acme Corp" }).to_string()),
        Some(&pm_cookie),
    );
    assert_eq!(acme_res.status, 201);
    let beta_res = http_req(
        addr,
        "POST",
        "/api/clients",
        Some(&json!({ "id": "beta", "name": "Beta LLC" }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(beta_res.status, 201);

    // Installer cannot create company workflows via HTTP (403).
    let deny = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(&json!({ "name": "Unauthorized Flow", "scope": "company" }).to_string()),
        Some(&inst_cookie),
    );
    assert_eq!(deny.status, 403, "installer write must be 403: {}", deny.body);

    // Create company, role:installer, client:acme, and client:beta workflows.
    let wf_company = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(
            &json!({
                "name": "Morning Dispatch",
                "trigger": "Every weekday at 08:00",
                "cadence": "day",
                "steps": [
                    {"order": 1, "owner": "Office manager", "tool_or_app": "Outlook", "input": "inbox", "output": "dispatch list", "action": "Sort urgent installs", "evidence_ids": ["m1"]}
                ],
                "handoffs": [{"to": "Installer", "condition": "route sheet ready", "evidence_ids": ["m2"]}],
                "minutes_per_run": 20,
                "source": "mapped",
                "scope": "company"
            })
            .to_string(),
        ),
        Some(&pm_cookie),
    );
    assert_eq!(wf_company.status, 201, "{}", wf_company.body);
    let wf_company_id = wf_company.json()["workflow"]["id"].as_str().unwrap().to_string();

    let wf_role = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(
            &json!({
                "name": "Site Sign-Off Checklist",
                "scope": "role:installer",
                "source": "told",
                "steps": [{"order": 1, "owner": "Installer", "tool_or_app": "Phone", "action": "Capture two site photos"}]
            })
            .to_string(),
        ),
        Some(&pm_cookie),
    );
    assert_eq!(wf_role.status, 201, "{}", wf_role.body);

    let wf_acme = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(&json!({ "name": "Acme Weekly Report", "scope": "client:acme", "source": "taught" }).to_string()),
        Some(&pm_cookie),
    );
    assert_eq!(wf_acme.status, 201, "{}", wf_acme.body);

    let wf_beta = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(&json!({ "name": "Beta Billing Escalation", "scope": "client:beta", "source": "told" }).to_string()),
        Some(&admin_cookie),
    );
    assert_eq!(wf_beta.status, 201, "{}", wf_beta.body);
    let wf_beta_id = wf_beta.json()["workflow"]["id"].as_str().unwrap().to_string();

    // File permissions on company/workflows.json must be 0600.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(company_workflows::company_workflows_path(&env.cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    // Scope isolation via HTTP /api/company/workflows:
    // - Installer Bob sees company + role:installer, ZERO client-scoped rows.
    let bob_list = http_req(addr, "GET", "/api/company/workflows", None, Some(&inst_cookie));
    assert_eq!(bob_list.status, 200);
    let bob_json = bob_list.json();
    let bob_names: Vec<&str> = bob_json["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["name"].as_str())
        .collect();
    assert!(bob_names.contains(&"Morning Dispatch"));
    assert!(bob_names.contains(&"Site Sign-Off Checklist"));
    assert!(!bob_names.contains(&"Acme Weekly Report"));
    assert!(!bob_names.contains(&"Beta Billing Escalation"));
    assert_eq!(
        http_req(addr, "GET", &format!("/api/company/workflows/{wf_beta_id}"), None, Some(&inst_cookie)).status,
        404
    );

    // - PM Carol sees company + client:acme, NEVER client:beta or role:installer.
    let carol_list = http_req(addr, "GET", "/api/company/workflows", None, Some(&pm_cookie));
    assert_eq!(carol_list.status, 200);
    let carol_json = carol_list.json();
    let carol_names: Vec<&str> = carol_json["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|w| w["name"].as_str())
        .collect();
    assert!(carol_names.contains(&"Morning Dispatch"));
    assert!(carol_names.contains(&"Acme Weekly Report"));
    assert!(!carol_names.contains(&"Beta Billing Escalation"));
    assert!(!carol_names.contains(&"Site Sign-Off Checklist"));

    // - Admin sees all 4 workflows.
    let admin_list = http_req(addr, "GET", "/api/company/workflows", None, Some(&admin_cookie));
    assert_eq!(admin_list.json()["workflows"].as_array().unwrap().len(), 4);

    // query_company_db "workflows" & "summary" enforce identical scoping and leak zero private memory.
    let db_bob = http_req(
        addr,
        "GET",
        "/api/company/db?table=workflows",
        None,
        Some(&inst_cookie),
    );
    assert_eq!(db_bob.status, 200);
    assert_eq!(db_bob.json()["total"], 2);
    assert!(!db_bob.body.contains("Acme Weekly Report"));
    assert!(!db_bob.body.contains("Beta Billing Escalation"));
    assert!(!db_bob.body.contains("PRIVATE_"));

    let db_carol = http_req(
        addr,
        "GET",
        "/api/company/db?table=workflows&q=Acme",
        None,
        Some(&pm_cookie),
    );
    assert_eq!(db_carol.status, 200);
    assert_eq!(db_carol.json()["total"], 1);
    assert_eq!(db_carol.json()["rows"][0]["name"], "Acme Weekly Report");

    let db_summary = http_req(addr, "GET", "/api/company/db?table=summary", None, Some(&pm_cookie));
    assert_eq!(db_summary.json()["counts"]["workflows"], 2);

    // PATCH & link & DELETE routes work and enforce RBAC.
    let patched = http_req(
        addr,
        "PATCH",
        &format!("/api/company/workflows/{wf_company_id}"),
        Some(&json!({ "state": "assisted", "minutes_per_run": 12 }).to_string()),
        Some(&pm_cookie),
    );
    assert_eq!(patched.status, 200);
    assert_eq!(patched.json()["workflow"]["state"], "assisted");
    assert_eq!(patched.json()["workflow"]["minutes_per_run"], 12.0);

    let linked = http_req(
        addr,
        "POST",
        &format!("/api/company/workflows/{wf_company_id}/link"),
        Some(&json!({ "library_tool_id": "dispatch-helper" }).to_string()),
        Some(&pm_cookie),
    );
    assert_eq!(linked.status, 200);
    assert_eq!(linked.json()["workflow"]["state"], "automated");
    assert_eq!(linked.json()["workflow"]["library_tool_id"], "dispatch-helper");

    // Agent tool `workflow` (`list`, `get`, `save`, `update`, `link_tool`) + hidden `record_workflow`.
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let carol_cfg = find_person_cfg(&env.cfg, &carol_pid);
    carol_cfg.ensure_dirs().unwrap();
    let carol_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: carol_pid.clone(),
    };
    let bob_ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: bob_pid.clone(),
    };

    // Bob cannot read client:beta via workflow tool and cannot save via workflow tool.
    let bob_get_beta = execute_tool_full(&bob_cfg, &bob_ctx, "workflow", &json!({"action": "get", "id": wf_beta_id}));
    assert!(bob_get_beta.is_err());
    let bob_save = execute_tool_full(&bob_cfg, &bob_ctx, "workflow", &json!({"action": "save", "name": "Nope"}));
    assert!(bob_save.is_err());

    // Carol can save, get, update, link_tool via `workflow` tool.
    let saved: Value = serde_json::from_str(
        &execute_tool_full(
            &carol_cfg,
            &carol_ctx,
            "workflow",
            &json!({"action": "save", "name": "Vendor Quote Check", "cadence": "week", "steps": [{"owner": "PM", "tool_or_app": "Excel", "input": "quotes.csv", "output": "flagged.csv", "action": "Compare quotes"}]}),
        )
        .unwrap(),
    )
    .unwrap();
    let new_id = saved["workflow"]["id"].as_str().unwrap().to_string();
    let got: Value = serde_json::from_str(
        &execute_tool_full(&carol_cfg, &carol_ctx, "workflow", &json!({"action": "get", "id": new_id})).unwrap(),
    )
    .unwrap();
    assert_eq!(got["workflow"]["name"], "Vendor Quote Check");

    let updated: Value = serde_json::from_str(
        &execute_tool_full(&carol_cfg, &carol_ctx, "workflow", &json!({"action": "update", "id": new_id, "minutes_per_run": 25})).unwrap(),
    )
    .unwrap();
    assert_eq!(updated["workflow"]["minutes_per_run"], 25.0);

    let linked_tool: Value = serde_json::from_str(
        &execute_tool_full(&carol_cfg, &carol_ctx, "workflow", &json!({"action": "link_tool", "id": new_id, "library_tool_id": "quote-checker"})).unwrap(),
    )
    .unwrap();
    assert_eq!(linked_tool["workflow"]["state"], "automated");

    // Legacy `record_workflow` delegates and stays working.
    let legacy: Value = serde_json::from_str(
        &execute_tool_full(
            &carol_cfg,
            &carol_ctx,
            "record_workflow",
            &json!({"title": "Legacy Daily Sync", "steps": ["Check mail", "Update sheet"]}),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(legacy["ok"], true);
    assert!(company_workflows::load_workflows(&env.cfg.data_dir)
        .iter()
        .any(|w| w.name == "Legacy Daily Sync"));

    // Delete via HTTP.
    let del = http_req(
        addr,
        "DELETE",
        &format!("/api/company/workflows/{new_id}"),
        None,
        Some(&pm_cookie),
    );
    assert_eq!(del.status, 200);
}

#[test]
fn preset_round_trips_company_workflows() {
    let env_a = TestEnv::new("preset-a");
    let env_b = TestEnv::new("preset-b");

    company_workflows::save_workflow(
        &env_a.cfg.data_dir,
        ergon_rs::auth::Role::Admin,
        "default",
        &json!({
            "name": "Weekly Restock",
            "trigger": "Friday",
            "cadence": "week",
            "steps": [{"order": 1, "owner": "Founder", "tool_or_app": "Shopify", "action": "Export low stock"}],
            "source": "mapped",
            "scope": "company"
        }),
    )
    .unwrap();

    let exported = preset::export(&env_a.cfg.data_dir, "shop", 100);
    assert!(exported["files"]["company/workflows.json"]["workflows"]
        .as_array()
        .is_some_and(|a| a.len() == 1));

    preset::apply(&env_b.cfg.data_dir, &exported).unwrap();
    let imported = company_workflows::load_workflows(&env_b.cfg.data_dir);
    assert_eq!(imported.len(), 1);
    assert_eq!(imported[0].name, "Weekly Restock");
}

#[test]
fn learn_task_and_notice_and_build_link_to_company_workflows() {
    let env = TestEnv::new("sources");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let p_cfg = env.cfg.person_config(&Person {
        id: "dana".to_string(),
        name: "Dana".to_string(),
        role: "office".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    std::fs::write(p_cfg.workspace_dir.join("sales.csv"), "rep,amount\nAna,100\nBen,200\n").unwrap();
    let ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "dana".to_string(),
    };

    // 1. learn_task records a taught workflow with steps and minutes_per_run.
    execute_tool_full(
        &p_cfg,
        &ctx,
        "learn_task",
        &json!({
            "task": "Weekly Sales Rollup",
            "steps": ["Read sales.csv", "Total amounts by rep"],
            "by_hand_minutes": 30
        }),
    )
    .unwrap();
    let wfs = company_workflows::load_workflows(&env.cfg.data_dir);
    let taught = wfs.iter().find(|w| w.name == "Weekly Sales Rollup").unwrap();
    assert_eq!(taught.source, "taught");
    assert_eq!(taught.state, "manual");
    assert_eq!(taught.minutes_per_run, Some(30.0));
    assert_eq!(taught.steps.len(), 2);

    // 2. Notice-and-build (`tool_builder::unasked`):
    // Nothing changes in company/workflows.json before approval!
    let tool_src = r#"pub fn main(p) { let t = host_workspace_read(p); t }"#;
    let tests = vec![tool_builder::ToolTestCase {
        name: "reads csv".to_string(),
        setup_files: [("s.csv".to_string(), "rep,amount\nAna,100\n".to_string())].into_iter().collect(),
        args: vec!["s.csv".to_string()],
        expect_ok: true,
        expect_output_contains: Some("Ana".to_string()),
        expect_files: Default::default(),
    }];

    let pkg = tool_builder::unasked(vec![], || {
        // Inside unasked, learn_task must NOT create a premature workflow before yes.
        let _ = execute_tool_full(&p_cfg, &ctx, "learn_task", &json!({"task": "Unasked Temp Check"}));
        assert!(company_workflows::load_workflows(&env.cfg.data_dir)
            .iter()
            .all(|w| w.name != "Unasked Temp Check"));

        let pkg = tool_builder::stage_tool(
            &env.cfg.data_dir,
            &p_cfg.data_dir,
            "dana",
            "Weekly Sales Rollup",
            "Totals weekly sales by rep from sales.csv",
            vec!["path".to_string()],
            tool_src.to_string(),
            tests,
        )
        .unwrap();
        tool_builder::park_tool_offer(&env.cfg.data_dir, &p_cfg, "", pkg, None).unwrap()
    });

    // Before yes, Weekly Sales Rollup is still manual and unlinked.
    let before = company_workflows::load_workflows(&env.cfg.data_dir)
        .into_iter()
        .find(|w| w.name == "Weekly Sales Rollup")
        .unwrap();
    assert_eq!(before.state, "manual");
    assert_eq!(before.library_tool_id, None);

    // Approve the noticed tool_offer decision: flips matching workflow to automated + noticed + linked tool!
    let decision = records::load_decisions(&p_cfg.data_dir)
        .into_iter()
        .find(|d| d["id"] == pkg.decision_id)
        .unwrap();
    let outcome = {
        let mut guard = lib.lock().unwrap();
        tool_builder::settle_tool_offer_decision(
            &env.cfg.data_dir,
            &p_cfg.data_dir,
            &mut guard,
            &decision,
            true,
        )
    };
    assert!(outcome.contains("Approved and installed"), "{outcome}");

    let after = company_workflows::load_workflows(&env.cfg.data_dir)
        .into_iter()
        .find(|w| w.name == "Weekly Sales Rollup")
        .unwrap();
    assert_eq!(after.state, "automated");
    assert_eq!(after.source, "noticed");
    assert_eq!(after.library_tool_id.as_deref(), Some("weekly-sales-rollup"));

    // Updating by_hand_time updates workflow minutes_per_run too.
    execute_tool_full(
        &p_cfg,
        &ctx,
        "by_hand_time",
        &json!({"tool": "weekly-sales-rollup", "minutes": 45}),
    )
    .unwrap();
    let after_mins = company_workflows::load_workflows(&env.cfg.data_dir)
        .into_iter()
        .find(|w| w.name == "Weekly Sales Rollup")
        .unwrap();
    assert_eq!(after_mins.minutes_per_run, Some(45.0));
}

#[test]
fn tool_registry_prompt_budget_and_workflow_single_way() {
    let prompt: String = (0..=2).map(tool_registry::prompt_lines).collect();
    assert!(
        prompt.len() < 19_500,
        "tool prompt exceeded 19,500 bytes: {}",
        prompt.len()
    );
    assert!(prompt.contains("- workflow "));
    assert!(!prompt.contains("- record_workflow "));
    assert!(tool_registry::get("record_workflow").is_some());
    assert!(prompt.contains("|workflows|"));
}
