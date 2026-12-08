//! Comprehensive integration & unit tests for v0.48 capabilities:
//! 1. Proactive Teammate Adaptation, Tactful System Prompting & CLI-Anything/LeanREA Integration
//! 2. Full Desktop / Computer Control + Admin Remote Control + `ergon pair-desktop` CLI
//! 3. Employee & Agent Support Tickets -> Management Hub (HMAC + Idempotent) + Support Agent
//! 4. Voice Calls Endpoint (`GET /api/voice/config`, `POST /api/voice/turn`)

use ergon_rs::{
    cli_anything, desktop_control, execute_tool_full, library, records, serve_with_gate,
    support_tickets, system_prompt, Config, Person, ToolCtx,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::Command;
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
            "v048-{}-{}-{label}",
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
    extra_headers: &[(&str, &str)],
    body: Option<Value>,
) -> HttpResp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let payload = body
        .as_ref()
        .map(|b| serde_json::to_string(b).unwrap())
        .unwrap_or_default();
    let mut raw = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n"
    );
    if let Some(c) = cookie {
        raw.push_str(&format!("Cookie: {c}\r\n"));
    }
    for (k, v) in extra_headers {
        raw.push_str(&format!("{k}: {v}\r\n"));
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

fn setup_admin_and_employees(addr: SocketAddr) -> (String, String, String) {
    let r = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        None,
        &[],
        Some(json!({
            "username": "admin",
            "password": "AdminPassword123!",
            "display_name": "Admin Boss",
        })),
    );
    assert_eq!(r.status, 201, "setup failed: {}", r.body);
    let admin_cookie = r.session_cookie().expect("admin session cookie");

    for (uname, name) in [("alice", "Alice"), ("bob", "Bob")] {
        let cu = http_req(
            addr,
            "POST",
            "/api/auth/users",
            Some(&admin_cookie),
            &[],
            Some(json!({
                "username": uname,
                "password": "UserPassword123!",
                "display_name": name,
                "role": "member",
                "person_id": uname,
            })),
        );
        assert_eq!(cu.status, 201, "create {uname} failed: {}", cu.body);
    }

    let alice_login = http_req(
        addr,
        "POST",
        "/api/auth/login",
        None,
        &[],
        Some(json!({ "username": "alice", "password": "UserPassword123!" })),
    );
    assert_eq!(alice_login.status, 200);
    let alice_cookie = alice_login.session_cookie().unwrap();

    let bob_login = http_req(
        addr,
        "POST",
        "/api/auth/login",
        None,
        &[],
        Some(json!({ "username": "bob", "password": "UserPassword123!" })),
    );
    assert_eq!(bob_login.status, 200);
    let bob_cookie = bob_login.session_cookie().unwrap();

    (admin_cookie, alice_cookie, bob_cookie)
}

#[test]
fn on_a_shared_server_ticket_and_other_peoples_team_boards_are_for_administrators() {
    // Files a ticket, so it must not run while another test points tickets at its own hub.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    use ergon_rs::swarm::routes::{dispatch_swarm_route, SwarmRouteRequest};
    use ergon_rs::swarm::scheduler::execute_swarm_tool_with_events;
    let env = TestEnv::new("shared-boards");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, alice, _bob) = setup_admin_and_employees(addr);
    let me = http_req(addr, "GET", "/api/auth/me", Some(&admin_cookie), &[], None).json();
    let admin = me["user"]["person_id"].as_str().unwrap_or_else(|| panic!("{me}")).to_string();
    let root = env.cfg.data_dir.clone();
    let ctx = |person: &str| ToolCtx {
        library: Arc::new(Mutex::new(library::Library::load(&root))),
        root_data_dir: root.clone(),
        person_id: person.to_string(),
    };
    let cfg_of = |person: &str| {
        let c = env.cfg.person_config(&Person {
            id: person.to_string(),
            name: person.to_string(),
            role: "member".to_string(),
        });
        c.ensure_dirs().unwrap();
        c
    };
    let call = |person: &str, args: Value| {
        execute_swarm_tool_with_events(&cfg_of(person), &ctx(person), "swarm", &args, None).unwrap()
    };
    // The administrator opens a board for a support ticket.
    call(&admin, json!({"action": "status", "ticket_id": "tkt-7"})).unwrap();

    let refused = call("alice", json!({"action": "status", "ticket_id": "tkt-7"})).unwrap_err();
    assert!(refused.contains("administrator"), "{refused}");
    for path in [
        "/api/swarms?include_tickets=1",
        "/api/swarms/ticket-tkt-7",
        "/api/swarms/ticket-tkt-7?ticket_id=tkt-7",
    ] {
        let r = http_req(addr, "GET", path, Some(&alice), &[], None);
        assert!(!r.body.contains("ticket-tkt-7\""), "{path}: {} {}", r.status, r.body);
    }
    let made = http_req(addr, "POST", "/api/swarms", Some(&alice), &[], Some(json!({"ticket_id": "tkt-7"})));
    assert_eq!(made.status, 403, "{}", made.body);

    // The administrator still sees it.
    let route = SwarmRouteRequest {
        method: "GET",
        path: "/api/swarms",
        query: "include_tickets=1",
        body: &[],
        if_match: None,
    };
    let listed = dispatch_swarm_route(&cfg_of(&admin), &root, &admin, None, &route).unwrap();
    assert!(String::from_utf8_lossy(&listed.body).contains("ticket-tkt-7"));
}

#[test]
fn only_an_administrator_installs_or_removes_the_voice_engine() {
    use ergon_rs::auth::{route_access, RouteAccess};
    // The install route is checked here without calling it: a call starts a real download.
    for path in ["/api/voice/install", "/api/voice/install/cancel", "/api/voice/uninstall"] {
        assert_eq!(route_access("POST", path), RouteAccess::RequireAdmin, "{path}");
    }
    assert_eq!(route_access("POST", "/api/voice/turn"), RouteAccess::AuthenticatedSelf);

    let env = TestEnv::new("voice-admin");
    let addr = spawn_server(env.cfg.clone());
    let (admin, alice, _bob) = setup_admin_and_employees(addr);
    let refused = http_req(addr, "POST", "/api/voice/install/cancel", Some(&alice), &[], Some(json!({})));
    assert_eq!(refused.status, 403, "{}", refused.body);
    // The screens need to know who may see the install and remove buttons.
    for (cookie, expected) in [(&admin, true), (&alice, false)] {
        for path in ["/api/voice/status", "/api/voice/config"] {
            let v = http_req(addr, "GET", path, Some(cookie), &[], None).json();
            assert_eq!(v["can_manage"], json!(expected), "{path}: {v}");
        }
    }
}

#[test]
fn on_a_shared_server_an_offline_computer_is_offline_not_the_server() {
    // Other tests here switch on the stand-in screen driver for the whole
    // process; this one is about what happens without it.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::remove_var("ERGON_DESKTOP_DRIVER");
    let env = TestEnv::new("offline-node");
    let root = env.cfg.data_dir.clone();
    let token = desktop_control::mint_pair_token(&root, "alice", "alice", "laptop", None).unwrap();
    let raw = token["token"].as_str().unwrap_or_else(|| panic!("{token}"));
    let node = desktop_control::pair_node_with_token(&root, raw, "Alice laptop", "linux", "x86_64", Some("auto"))
        .unwrap_or_else(|_| panic!("pairing failed"));
    let addr = spawn_server(env.cfg.clone());
    setup_admin_and_employees(addr);
    // "status" only reports, so a wrong fallback here cannot touch a real screen.
    for admin in [false, true] {
        let out = desktop_control::execute_desktop_action(
            &root, "alice", admin, Some(&node.id), "status", &json!({}),
        );
        match out {
            Ok(v) => panic!("ran on this server instead of the paired computer: {}", v.result),
            Err(e) => assert!(format!("{e:?}").contains("not connected"), "{e:?}"),
        }
    }
}

#[test]
fn setting_up_a_computer_again_leaves_one_and_the_assistant_uses_the_latest() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    let env = TestEnv::new("paired-again");
    let root = env.cfg.data_dir.clone();
    let pair = |name: &str| {
        let token = desktop_control::mint_pair_token(&root, "alice", "alice", "pc", None).unwrap();
        desktop_control::pair_node_with_token(&root, token["token"].as_str().unwrap(), name, "windows", "x86_64", Some("sim"))
            .unwrap_or_else(|_| panic!("pairing failed"))
    };
    pair("OLD-PC");
    pair("OFFICE-PC");
    let again = pair("OFFICE-PC"); // Ergon set up a second time on the same computer
    let names: Vec<String> = desktop_control::list_nodes_for(&root, "alice", false).into_iter().map(|n| n.name).collect();
    assert_eq!(names, ["OLD-PC", "OFFICE-PC"]);
    let out = desktop_control::execute_desktop_action(&root, "alice", false, None, "status", &json!({}))
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.node_id, again.id);
    std::env::remove_var("ERGON_DESKTOP_DRIVER");
}

#[test]
fn a_server_several_people_sign_in_to_gives_the_assistant_no_programs() {
    let env = TestEnv::new("shared-no-programs");
    let p_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx {
        library: Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir))),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };
    // One person's own computer: programs exist, and one waits for approval.
    assert!(system_prompt(&p_cfg, &[]).contains("run_cli_adapter"));
    let early = cli_anything::run_cli_adapter(&p_cfg, &json!({"program": "git", "args": ["init"]})).unwrap();
    assert!(matches!(early, cli_anything::RunCliOutcome::Parked { .. }));

    let addr = spawn_server(env.cfg.clone());
    setup_admin_and_employees(addr);

    for (tool, args) in [
        ("run_cli_adapter", json!({"program": "ls", "args": ["."]})),
        ("discover_software", json!({"binary": "git"})),
    ] {
        let err = execute_tool_full(&p_cfg, &ctx, tool, &args).unwrap_err();
        assert!(err.contains("shared server"), "{tool}: {err}");
    }
    // Neither does an approval given for a card parked before the others joined.
    let decisions = records::load_decisions(&p_cfg.data_dir);
    let decision = decisions.iter().find(|d| d["kind"] == "cli_adapter").unwrap();
    let outcome = cli_anything::settle_cli_adapter_decision(&p_cfg, decision, true);
    assert!(outcome.contains("shared server"), "{outcome}");
    assert!(!p_cfg.workspace_dir.join(".git").exists());
    // And the assistant is not told it has them.
    let prompt = system_prompt(&p_cfg, &[]);
    for name in ["run_cli_adapter", "discover_software"] {
        if let Some(at) = prompt.find(name) {
            let from = prompt[..at].char_indices().rev().nth(160).map_or(0, |(i, _)| i);
            panic!("prompt still offers {name}: ...{}...", &prompt[from..at + name.len()]);
        }
    }
}

#[test]
fn pillar1_workflow_recording_dismissal_memory_and_cli_adapter_safety() {
    let env = TestEnv::new("pillar1");
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let p_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    });
    p_cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };

    // 1. Workflow recording: 1st observation -> no offer; 2nd -> single quiet offer; 3rd -> no repeat offer
    let r1: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "record_workflow",
            &json!({
                "title": "Friday Invoice Rollup",
                "trigger_pattern": "friday rollup",
                "steps": ["collect csvs", "export pdf"],
                "conventions": ["Use YYYY-MM-DD filename prefix"],
                "approved_commands": ["git status"],
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(r1["workflow"]["confirmation_count"], json!(1));
    assert_eq!(r1["should_offer_takeover"], json!(false));

    let wf_id = r1["workflow"]["id"].as_str().unwrap().to_string();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(cli_anything::recorded_workflows_path(&p_cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "recorded_workflows.json must be 0600");
    }

    let r2: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "record_workflow",
            &json!({
                "title": "Friday Invoice Rollup",
                "trigger_pattern": "friday rollup",
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(r2["workflow"]["confirmation_count"], json!(2));
    assert_eq!(r2["should_offer_takeover"], json!(true));

    let r3: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "record_workflow",
            &json!({ "title": "Friday Invoice Rollup" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(r3["should_offer_takeover"], json!(false));
    assert_eq!(r3["already_offered"], json!(true));

    // HTTP endpoints for recorded workflows & permanent dismissal
    let addr = spawn_server(env.cfg.clone());
    let (_admin_c, alice_c, _bob_c) = setup_admin_and_employees(addr);

    let list_resp = http_req(addr, "GET", "/api/workflows/recorded", Some(&alice_c), &[], None);
    assert_eq!(list_resp.status, 200);
    assert_eq!(list_resp.json()["count"], json!(1));

    let dismiss_resp = http_req(
        addr,
        "POST",
        &format!("/api/workflows/recorded/{wf_id}/toggle"),
        Some(&alice_c),
        &[],
        Some(json!({ "dismissed": true })),
    );
    assert_eq!(dismiss_resp.status, 200);
    assert_eq!(dismiss_resp.json()["workflow"]["dismissed"], json!(true));
    assert_eq!(dismiss_resp.json()["workflow"]["auto_takeover"], json!(false));

    // Re-enabling auto_takeover while permanently dismissed is refused
    let bad_toggle = http_req(
        addr,
        "POST",
        &format!("/api/workflows/recorded/{wf_id}/toggle"),
        Some(&alice_c),
        &[],
        Some(json!({ "auto_takeover": true })),
    );
    assert_eq!(bad_toggle.status, 400);

    // Subsequent record_workflow permanently respects dismissal
    let r4: Value = serde_json::from_str(
        &execute_tool_full(
            &p_cfg,
            &ctx,
            "record_workflow",
            &json!({ "title": "Friday Invoice Rollup" }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(r4["permanently_dismissed"], json!(true));
    assert_eq!(r4["should_offer_takeover"], json!(false));

    // System prompt includes Proactive Teammate & Tact Charter + learned habits
    let prompt = system_prompt(&p_cfg, &[]);
    assert!(prompt.contains("PROACTIVE TEAMMATE & TACT CHARTER"));
    assert!(prompt.contains("Friday Invoice Rollup"));
    assert!(prompt.contains("NEVER offer takeover again"));

    // 2. discover_software & run_cli_adapter safety. Programs exist only on one person's own
    // computer, so these run on a desk without the accounts made above.
    let desk = TestEnv::new("pillar1-desk");
    let desk_cfg = desk.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    });
    desk_cfg.ensure_dirs().unwrap();
    let desk_ctx = ToolCtx {
        library: Arc::new(Mutex::new(library::Library::load(&desk.cfg.data_dir))),
        root_data_dir: desk.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };
    let disc_ok: Value = serde_json::from_str(
        &execute_tool_full(&desk_cfg, &desk_ctx, "discover_software", &json!({ "binary": "git" }))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(disc_ok["ok"], json!(true));
    assert_eq!(disc_ok["tool"]["binary"], json!("git"));

    assert!(
        execute_tool_full(&desk_cfg, &desk_ctx, "discover_software", &json!({ "binary": "bash" })).is_err(),
        "shell binaries must be blocked in discover_software"
    );
    assert!(
        execute_tool_full(&desk_cfg, &desk_ctx, "discover_software", &json!({ "binary": "git;id" })).is_err(),
        "shell injection in binary name must be blocked"
    );

    // run_cli_adapter blocks shell strings, shells, path traversal, and host paths outside workspace
    assert!(execute_tool_full(
        &desk_cfg,
        &desk_ctx,
        "run_cli_adapter",
        &json!({ "program": "sh", "args": ["-c", "id"] })
    )
    .is_err());
    assert!(execute_tool_full(
        &desk_cfg,
        &desk_ctx,
        "run_cli_adapter",
        &json!({ "program": "ls", "args": "-la" })
    )
    .is_err());
    assert!(execute_tool_full(
        &desk_cfg,
        &desk_ctx,
        "run_cli_adapter",
        &json!({ "program": "ls", "args": ["../../etc/passwd"] })
    )
    .is_err());
    assert!(execute_tool_full(
        &desk_cfg,
        &desk_ctx,
        "run_cli_adapter",
        &json!({ "program": "cat", "args": ["/etc/passwd"] })
    )
    .is_err());

    // Safe workspace-confined read-only invocation succeeds
    std::fs::write(desk_cfg.workspace_dir.join("hello.txt"), "hi\n").unwrap();
    let ls_res: Value = serde_json::from_str(
        &execute_tool_full(
            &desk_cfg,
            &desk_ctx,
            "run_cli_adapter",
            &json!({ "program": "ls", "args": ["."], "timeout_secs": 10 }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(ls_res["ok"], json!(true));
    assert!(ls_res["stdout"].as_str().unwrap().contains("hello.txt"));

    // Mutating/unknown command parks on workspace decision card when not pre-approved
    let parked = execute_tool_full(
        &desk_cfg,
        &desk_ctx,
        "run_cli_adapter",
        &json!({ "program": "git", "args": ["init"] }),
    )
    .unwrap();
    assert!(
        parked.starts_with("parked for your person's approval"),
        "expected parked decision, got: {parked}"
    );
    let decisions = records::load_decisions(&desk_cfg.data_dir);
    assert!(decisions.iter().any(|d| d["kind"] == "cli_adapter" && d["status"] == "pending"));

    // Pre-approved command in recorded_workflows runs directly without parking
    let r_auto = execute_tool_full(
        &p_cfg,
        &ctx,
        "record_workflow",
        &json!({
            "title": "Auto Git Version",
            "approved_commands": ["python3 --version"]
        }),
    )
    .unwrap();
    let auto_id = serde_json::from_str::<Value>(&r_auto).unwrap()["workflow"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let toggle_auto = http_req(
        addr,
        "POST",
        &format!("/api/workflows/recorded/{auto_id}/toggle"),
        Some(&alice_c),
        &[],
        Some(json!({ "auto_takeover": true })),
    );
    assert_eq!(toggle_auto.status, 200);
    assert!(cli_anything::is_command_preapproved(
        &p_cfg.data_dir,
        "python3",
        &["--version".to_string()]
    ));
}

#[test]
fn pillar2_desktop_control_isolation_admin_remote_and_cli_pair() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");

    let env = TestEnv::new("pillar2");
    let addr = spawn_server(env.cfg.clone());
    let (admin_c, alice_c, bob_c) = setup_admin_and_employees(addr);

    // Bob mints a pairing token for himself
    let tok_resp = http_req(
        addr,
        "POST",
        "/api/desktop/pair-token",
        Some(&bob_c),
        &[],
        Some(json!({ "label": "Bob Workstation" })),
    );
    assert_eq!(tok_resp.status, 201, "mint pair token: {}", tok_resp.body);
    let raw_token = tok_resp.json()["token"].as_str().unwrap().to_string();
    assert!(raw_token.starts_with("ergd_"));

    // Raw token must NEVER be stored in plaintext in desktop_nodes.json
    let nodes_disk = std::fs::read_to_string(desktop_control::nodes_path(&env.cfg.data_dir)).unwrap();
    assert!(
        !nodes_disk.contains(&raw_token),
        "raw ergd_ token leaked in desktop_nodes.json!"
    );

    // Alice cannot mint a pairing token for Bob
    let cross_mint = http_req(
        addr,
        "POST",
        "/api/desktop/pair-token",
        Some(&alice_c),
        &[],
        Some(json!({ "owner_person_id": "bob" })),
    );
    assert_eq!(cross_mint.status, 403);

    // Pair Bob's workstation using the `ergon pair-desktop` CLI binary subcommand!
    let bin_path = env!("CARGO_BIN_EXE_ergon");
    let cli_out = Command::new(bin_path)
        .args([
            "pair-desktop",
            "--server",
            &format!("http://{addr}"),
            "--token",
            &raw_token,
            "--name",
            "Bob-ThinkPad",
            "--json",
        ])
        .output()
        .expect("run ergon pair-desktop");
    assert!(
        cli_out.status.success(),
        "ergon pair-desktop failed: {}",
        String::from_utf8_lossy(&cli_out.stderr)
    );
    let paired_json: Value = serde_json::from_slice(&cli_out.stdout).unwrap();
    assert_eq!(paired_json["ok"], json!(true));
    let bob_node_id = paired_json["node"]["id"].as_str().unwrap().to_string();
    assert_eq!(paired_json["node"]["owner_person_id"], json!("bob"));

    // Reusing the same one-time token fails with 401
    let reuse = http_req(
        addr,
        "POST",
        "/api/desktop/pair",
        None,
        &[],
        Some(json!({ "token": raw_token, "name": "Replay" })),
    );
    assert_eq!(reuse.status, 401);

    // Alice's GET /api/desktop/nodes does NOT include Bob's node
    let alice_nodes = http_req(addr, "GET", "/api/desktop/nodes", Some(&alice_c), &[], None);
    assert_eq!(alice_nodes.status, 200);
    assert_eq!(alice_nodes.json()["nodes"].as_array().unwrap().len(), 0);

    // STRICT ISOLATION: Alice trying to view or control Bob's node -> 403
    let alice_screen = http_req(
        addr,
        "GET",
        &format!("/api/desktop/nodes/{bob_node_id}/screen"),
        Some(&alice_c),
        &[],
        None,
    );
    assert_eq!(alice_screen.status, 403);

    let alice_act = http_req(
        addr,
        "POST",
        &format!("/api/desktop/nodes/{bob_node_id}/action"),
        Some(&alice_c),
        &[],
        Some(json!({ "action": "click", "x": 10, "y": 20 })),
    );
    assert_eq!(alice_act.status, 403);

    // Also test desktop_action tool strict isolation for Alice -> Bob
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let alice_cfg = env.cfg.person_config(&Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    });
    alice_cfg.ensure_dirs().unwrap();
    let alice_ctx = ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "alice".to_string(),
    };
    let tool_err = execute_tool_full(
        &alice_cfg,
        &alice_ctx,
        "desktop_action",
        &json!({ "node_id": bob_node_id, "action": "screenshot" }),
    )
    .unwrap_err();
    assert!(tool_err.contains("403") || tool_err.contains("forbidden"));

    // Bob controls his own node via tool + HTTP
    let bob_cfg = env.cfg.person_config(&Person {
        id: "bob".to_string(),
        name: "Bob".to_string(),
        role: "member".to_string(),
    });
    bob_cfg.ensure_dirs().unwrap();
    let bob_ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: "bob".to_string(),
    };
    let bob_tool = execute_tool_full(&bob_cfg, &bob_ctx, "desktop_action", &json!({ "action": "windows" })).unwrap();
    assert!(bob_tool.contains("mail.exe"), "{bob_tool}");

    let bob_screen = http_req(
        addr,
        "GET",
        &format!("/api/desktop/nodes/{bob_node_id}/screen"),
        Some(&bob_c),
        &[],
        None,
    );
    assert_eq!(bob_screen.status, 200);
    assert_eq!(bob_screen.json()["mime_type"], json!("image/png"));
    assert!(!bob_screen.json()["image_base64"].as_str().unwrap().is_empty());

    // Non-admin cannot view /api/desktop/sessions -> 403
    let bob_sessions = http_req(addr, "GET", "/api/desktop/sessions", Some(&bob_c), &[], None);
    assert_eq!(bob_sessions.status, 403);

    // Admin remote view & control succeeds + audit logged
    let admin_nodes = http_req(addr, "GET", "/api/desktop/nodes", Some(&admin_c), &[], None);
    assert_eq!(admin_nodes.status, 200);
    assert_eq!(admin_nodes.json()["nodes"].as_array().unwrap().len(), 1);

    let admin_screen = http_req(
        addr,
        "GET",
        &format!("/api/desktop/nodes/{bob_node_id}/screen"),
        Some(&admin_c),
        &[],
        None,
    );
    assert_eq!(admin_screen.status, 200);
    assert_eq!(admin_screen.json()["is_admin_remote"], json!(true));

    let admin_type = http_req(
        addr,
        "POST",
        &format!("/api/desktop/nodes/{bob_node_id}/action"),
        Some(&admin_c),
        &[],
        Some(json!({ "action": "type_text", "text": "diagnostic check" })),
    );
    assert_eq!(admin_type.status, 200);
    assert_eq!(admin_type.json()["is_admin_remote"], json!(true));

    let sessions = http_req(addr, "GET", "/api/desktop/sessions", Some(&admin_c), &[], None);
    assert_eq!(sessions.status, 200);
    let sj = sessions.json();
    assert_eq!(sj["audit_chain_verified"], json!(true));
    assert!(!sj["sessions"].as_array().unwrap().is_empty());
    assert!(sj["audit"].as_array().unwrap().len() >= 4);
}

#[test]
fn pillar3_support_tickets_redaction_hmac_idempotency_and_support_agent() {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    std::env::set_var("ERGON_SUPPORT_HUB_SECRET", "hub-hmac-secret-test-key");

    // Start Management Hub server and Employee server
    let hub_env = TestEnv::new("pillar3-hub");
    let hub_addr = spawn_server(hub_env.cfg.clone());
    let (hub_admin_c, _, _) = setup_admin_and_employees(hub_addr);

    std::env::set_var(
        "ERGON_SUPPORT_HUB_URL",
        format!("http://{hub_addr}/api/management/tickets/ingest"),
    );

    let emp_env = TestEnv::new("pillar3-emp");
    let emp_addr = spawn_server(emp_env.cfg.clone());
    let (emp_admin_c, alice_c, bob_c) = setup_admin_and_employees(emp_addr);

    // Pair a desktop node for Bob on employee server so Support Agent can inspect it
    let tok_resp = http_req(
        emp_addr,
        "POST",
        "/api/desktop/pair-token",
        Some(&bob_c),
        &[],
        Some(json!({ "label": "Bob Desk" })),
    );
    let raw_tok = tok_resp.json()["token"].as_str().unwrap().to_string();
    let pair_resp = http_req(
        emp_addr,
        "POST",
        "/api/desktop/pair",
        None,
        &[],
        Some(json!({ "token": raw_tok, "name": "Bob Desk", "driver": "sim" })),
    );
    assert_eq!(pair_resp.status, 201);
    let bob_node_id = pair_resp.json()["node"]["id"].as_str().unwrap().to_string();

    // Bob files a support ticket via tool with secrets in recent_failure -> scrubbed + relayed with HMAC
    let lib = Arc::new(Mutex::new(library::Library::load(&emp_env.cfg.data_dir)));
    let bob_cfg = emp_env.cfg.person_config(&Person {
        id: "bob".to_string(),
        name: "Bob Member".to_string(),
        role: "member".to_string(),
    });
    bob_cfg.ensure_dirs().unwrap();
    let bob_ctx = ToolCtx {
        library: lib,
        root_data_dir: emp_env.cfg.data_dir.clone(),
        person_id: "bob".to_string(),
    };

    let tkt_out: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "file_support_ticket",
            &json!({
                "title": "Printer spooler stuck",
                "description": "Cannot print PDF invoices",
                "category": "machine",
                "severity": "high",
                "idempotency_key": "bob-ticket-idem-001",
                "recent_failure": "ERGON_SUPPORT_HUB_SECRET=hub-hmac-secret-test-key Bearer sk-secret1234567890 ergk_live_abcdef123456 spooler timeout",
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(tkt_out["ok"], json!(true));
    assert_eq!(tkt_out["ticket"]["relayed_to_hub"], json!(true));
    let tkt_id = tkt_out["ticket"]["id"].as_str().unwrap().to_string();
    let diag_str = tkt_out["ticket"]["diagnostics"].to_string();
    assert!(!diag_str.contains("hub-hmac-secret-test-key"), "secret leaked in diagnostics");
    assert!(!diag_str.contains("sk-secret1234567890"), "API key leaked in diagnostics");
    assert!(!diag_str.contains("ergk_live_abcdef123456"), "ergk key leaked in diagnostics");
    assert_eq!(
        tkt_out["ticket"]["diagnostics"]["paired_node_id"],
        json!(bob_node_id)
    );

    // Retry with same idempotency_key -> deduplicated, zero duplicate relay
    let retry_out: Value = serde_json::from_str(
        &execute_tool_full(
            &bob_cfg,
            &bob_ctx,
            "file_support_ticket",
            &json!({
                "title": "Printer spooler stuck",
                "description": "Retry",
                "idempotency_key": "bob-ticket-idem-001",
            }),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(retry_out["deduplicated"], json!(true));
    assert_eq!(retry_out["ticket"]["id"], json!(tkt_id));

    // Check Hub received exactly 1 ticket
    let hub_tickets = http_req(
        hub_addr,
        "GET",
        "/api/management/tickets",
        Some(&hub_admin_c),
        &[],
        None,
    );
    assert_eq!(hub_tickets.status, 200);
    assert_eq!(hub_tickets.json()["tickets"].as_array().unwrap().len(), 1);

    // Invalid HMAC on /api/management/tickets/ingest -> 401
    let bad_ingest = http_req(
        hub_addr,
        "POST",
        "/api/management/tickets/ingest",
        None,
        &[("X-Ergon-Signature", "sha256=0000000000000000000000000000000000000000000000000000000000000000")],
        Some(json!({ "ticket": { "id": "tkt-bad" } })),
    );
    assert_eq!(bad_ingest.status, 401);

    // Duplicate ingest with valid HMAC + timestamp/nonce -> 200 deduplicated
    let dup_payload = json!({
        "idempotency_key": "bob-ticket-idem-001",
        "ticket": tkt_out["ticket"],
    });
    let dup_bytes = serde_json::to_vec(&dup_payload).unwrap();
    let ts = (records::now_millis() / 1000).to_string();
    let nonce = "test-dup-nonce-001";
    let sig = support_tickets::sign_hub_payload_with_meta(
        "hub-hmac-secret-test-key",
        ts.parse().unwrap(),
        nonce,
        &dup_bytes,
    );
    let dup_ingest = http_req(
        hub_addr,
        "POST",
        "/api/management/tickets/ingest",
        None,
        &[
            ("X-Ergon-Signature", &sig),
            ("X-Ergon-Timestamp", &ts),
            ("X-Ergon-Delivery", nonce),
        ],
        Some(dup_payload),
    );
    assert_eq!(dup_ingest.status, 200);
    assert_eq!(dup_ingest.json()["deduplicated"], json!(true));

    // Replaying the exact same nonce -> 401 rejected
    let replay_ingest = http_req(
        hub_addr,
        "POST",
        "/api/management/tickets/ingest",
        None,
        &[
            ("X-Ergon-Signature", &sig),
            ("X-Ergon-Timestamp", &ts),
            ("X-Ergon-Delivery", nonce),
        ],
        Some(json!({
            "idempotency_key": "bob-ticket-idem-001",
            "ticket": tkt_out["ticket"],
        })),
    );
    assert_eq!(replay_ingest.status, 401);

    // Employee comment isolation: Alice cannot comment on Bob's ticket; Bob can
    let alice_comment = http_req(
        emp_addr,
        "POST",
        &format!("/api/support/tickets/{tkt_id}/comment"),
        Some(&alice_c),
        &[],
        Some(json!({ "body": "snooping" })),
    );
    assert_eq!(alice_comment.status, 403);

    let bob_comment = http_req(
        emp_addr,
        "POST",
        &format!("/api/support/tickets/{tkt_id}/comment"),
        Some(&bob_c),
        &[],
        Some(json!({ "body": "Still stuck after reboot" })),
    );
    assert_eq!(bob_comment.status, 200);

    // Non-admin cannot access management endpoints -> 403
    let alice_mgmt = http_req(
        emp_addr,
        "GET",
        "/api/management/tickets",
        Some(&alice_c),
        &[],
        None,
    );
    assert_eq!(alice_mgmt.status, 403);

    // Admin runs Specialized Support Agent -> diagnoses, remotely checks Bob's node, resolves cleanly
    let agent_resp = http_req(
        emp_addr,
        "POST",
        &format!("/api/management/tickets/{tkt_id}/run-support-agent"),
        Some(&emp_admin_c),
        &[],
        Some(json!({})),
    );
    assert_eq!(agent_resp.status, 200, "run-support-agent: {}", agent_resp.body);
    let aj = agent_resp.json();
    assert_eq!(aj["ok"], json!(true));
    assert_eq!(aj["ticket"]["status"], json!("resolved"));
    assert_eq!(aj["ticket"]["resolved_by"], json!("support-agent"));
    let resolution = aj["resolution"].as_str().unwrap();
    assert!(!resolution.is_empty());
    assert!(!resolution.contains("Rune"), "must never expose internal Rune jargon");
    assert!(aj["steps"].as_array().unwrap().len() >= 4);

    // Verify Admin remote control actions by Support Agent were audit-logged
    let sessions = http_req(
        emp_addr,
        "GET",
        "/api/desktop/sessions",
        Some(&emp_admin_c),
        &[],
        None,
    );
    assert_eq!(sessions.status, 200);
    assert_eq!(sessions.json()["audit_chain_verified"], json!(true));
    assert!(!sessions.json()["sessions"].as_array().unwrap().is_empty());

    std::env::remove_var("ERGON_SUPPORT_HUB_URL");
    std::env::remove_var("ERGON_SUPPORT_HUB_SECRET");
}

#[test]
fn pillar4_voice_config_and_turn_markdown_stripping_and_thread_persistence() {
    let env = TestEnv::new("pillar4");
    let addr = spawn_server(env.cfg.clone());
    let (_admin_c, alice_c, _bob_c) = setup_admin_and_employees(addr);

    // 1. GET /api/voice/config
    let cfg_resp = http_req(addr, "GET", "/api/voice/config", Some(&alice_c), &[], None);
    assert_eq!(cfg_resp.status, 200);
    let cj = cfg_resp.json();
    assert_eq!(cj["ok"], json!(true));
    assert_eq!(cj["enabled"], json!(true));
    assert_eq!(cj["person_id"], json!("alice"));
    assert_eq!(cj["default_voice"], json!("calm"));
    assert_eq!(cj["supports_browser_speech"], json!(true));

    // 2. Empty transcript -> 400
    let empty_resp = http_req(
        addr,
        "POST",
        "/api/voice/turn",
        Some(&alice_c),
        &[],
        Some(json!({ "transcript": "   " })),
    );
    assert_eq!(empty_resp.status, 400);

    // 3. Offline deterministic voice turn persists to thread
    let turn_resp = http_req(
        addr,
        "POST",
        "/api/voice/turn",
        Some(&alice_c),
        &[],
        Some(json!({ "transcript": "Summarize my open tasks" })),
    );
    assert_eq!(turn_resp.status, 200, "voice turn failed: {}", turn_resp.body);
    let tj = turn_resp.json();
    assert_eq!(tj["ok"], json!(true));
    let thread_id = tj["thread_id"].as_str().unwrap().to_string();
    assert!(!tj["reply_text"].as_str().unwrap().is_empty());
    assert!(!tj["spoken_text"].as_str().unwrap().is_empty());

    let thread_resp = http_req(
        addr,
        "GET",
        &format!("/api/threads/{thread_id}"),
        Some(&alice_c),
        &[],
        None,
    );
    assert_eq!(thread_resp.status, 200);
    let msgs = thread_resp.json()["messages"].as_array().unwrap().clone();
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["role"], json!("user"));
    assert_eq!(msgs[0]["content"], json!("Summarize my open tasks"));
    assert_eq!(msgs[1]["role"], json!("assistant"));

    // 4. Live mock OpenAI model voice turn strips markdown/code fences into crisp spoken_text
    let mock_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_addr = mock_listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = mock_listener.accept() {
            // Read the whole request: closing with bytes unread resets the
            // connection before the reply arrives.
            let mut request = Vec::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = s.read(&mut buf) {
                request.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&request);
                let complete = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let wanted = head
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    body.len() >= wanted
                });
                if n == 0 || complete {
                    break;
                }
            }
            let done_json = json!({
                "done": true,
                "summary": "### Update\n**All tasks are complete!**\n```bash\necho hidden\n```\nCheck [the report](https://example.com) for *details*."
            });
            let body = json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": done_json.to_string(),
                    }
                }],
                "usage": { "prompt_tokens": 10, "completion_tokens": 12 }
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

    let live_env = TestEnv::new("pillar4-live");
    let mut live_cfg = live_env.cfg.clone();
    live_cfg.model_base_url = format!("http://{mock_addr}/v1");
    live_cfg.model_id = "mock-model".to_string();
    live_cfg.api_key = Some("mock-key".to_string());
    let live_addr = spawn_server(live_cfg);
    let (_la, live_alice_c, _) = setup_admin_and_employees(live_addr);

    let live_turn = http_req(
        live_addr,
        "POST",
        "/api/voice/turn",
        Some(&live_alice_c),
        &[],
        Some(json!({ "transcript": "Give me a quick update" })),
    );
    assert_eq!(live_turn.status, 200, "live voice turn: {}", live_turn.body);
    let lj = live_turn.json();
    let spoken = lj["spoken_text"].as_str().unwrap();
    assert!(!spoken.contains("```"), "spoken_text must strip code fences: {spoken}");
    assert!(!spoken.contains("echo hidden"), "spoken_text must strip code block body: {spoken}");
    assert!(!spoken.contains("**"), "spoken_text must strip bold markers: {spoken}");
    assert!(!spoken.contains("###"), "spoken_text must strip heading markers: {spoken}");
    assert!(!spoken.contains("https://"), "spoken_text must strip link URLs: {spoken}");
    assert!(spoken.contains("All tasks are complete!"));
    assert!(spoken.contains("the report"));
}

/// Opens a live stream the way a window does and returns the status with the socket.
fn open_window(addr: SocketAddr, cookie: &str) -> (u16, TcpStream) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let raw = format!("GET /api/runs/stream HTTP/1.1\r\nHost: {addr}\r\nCookie: {cookie}\r\n\r\n");
    stream.write_all(raw.as_bytes()).unwrap();
    let mut status_line = [0u8; 12];
    stream.read_exact(&mut status_line).unwrap();
    let status = std::str::from_utf8(&status_line[9..]).unwrap().parse().unwrap();
    (status, stream)
}

#[test]
fn open_windows_do_not_use_up_the_hubs_request_capacity() {
    let env = TestEnv::new("live-windows");
    let addr = spawn_server(env.cfg.clone());
    let (admin, alice, bob) = setup_admin_and_employees(addr);

    // More open windows than the hub's 128 places for requests.
    let mut windows = Vec::new();
    for cookie in [&admin, &alice, &bob] {
        for _ in 0..50 {
            let (status, stream) = open_window(addr, cookie);
            assert_eq!(status, 200, "window {} was refused", windows.len() + 1);
            windows.push(stream);
        }
    }
    let me = http_req(addr, "GET", "/api/auth/me", Some(&alice), &[], None);
    assert_eq!(me.status, 200, "{}", me.body);

    // One person cannot take every live place.
    let mut more = Vec::new();
    for _ in 50..64 {
        let (status, stream) = open_window(addr, &alice);
        assert_eq!(status, 200);
        more.push(stream);
    }
    assert_eq!(open_window(addr, &alice).0, 429);
    assert_eq!(open_window(addr, &bob).0, 200);

    // Closing windows frees their places.
    drop(more);
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while open_window(addr, &alice).0 != 200 {
        assert!(std::time::Instant::now() < deadline, "closed windows were never released");
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[test]
fn on_a_shared_server_a_ticket_fix_never_runs_on_the_server_for_an_offline_computer() {
    // Files a ticket, so it must not run while another test points tickets at its own hub.
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let env = TestEnv::new("offline-fix");
    let root = env.cfg.data_dir.clone();
    let token = desktop_control::mint_pair_token(&root, "alice", "alice", "laptop", None).unwrap();
    let raw = token["token"].as_str().unwrap_or_else(|| panic!("{token}"));
    let node = desktop_control::pair_node_with_token(&root, raw, "Alice laptop", "linux", "x86_64", Some("auto"))
        .unwrap_or_else(|_| panic!("pairing failed"));
    let addr = spawn_server(env.cfg.clone());
    setup_admin_and_employees(addr);

    let (ticket, _) = support_tickets::create_ticket(
        &root,
        &root.join("people/alice"),
        "alice",
        "Alice",
        &json!({ "title": "Mail will not open", "description": "It closes at once.", "node_id": node.id }),
    )
    .unwrap();

    // Harmless markers: they show whether the fix landed on this machine.
    let marker = env.root.join("ran-on-the-server");
    let written = env.root.join("written-on-the-server.txt");
    for fix in [
        json!({ "fix_command": format!("echo ran > '{}'", marker.display()) }),
        json!({ "fix_file_path": written.display().to_string(), "fix_file_content": "x" }),
    ] {
        let out = ergon_rs::ticket_solver::solve_ticket_sync(&root, &env.cfg, &ticket.id, "admin", None, Some(&fix));
        assert!(!marker.exists() && !written.exists(), "{fix} was applied to the server: {out:?}");
    }
}

#[test]
fn a_server_only_this_machine_can_reach_offers_no_phone_address() {
    let env = TestEnv::new("loopback-urls");
    let addr = spawn_server(env.cfg.clone());
    let status = http_req(addr, "GET", "/api/status", None, &[], None).json();
    assert_eq!(status["network_urls"], json!([]), "{status}");
}
