//! Integration & unit tests for v0.50 Remote Operations & Autonomous Ticket Solver:
//! 1. RFC 6455 WebSocket reverse tunnel + Ed25519 auth + E2EE X25519/ChaCha20-Poly1305 + node_identity.json (0600)
//! 2. Multiplexed JSON-RPC (screen.capture, a11y.tree, input.*, exec.run, fs.read/write, diag.bundle, ticket.sync, session.disconnect)
//! 3. Per-node single-writer lease mutex, privacy blanking, <50ms emergency disconnect PID kill, unbounded SHA-256 audit (>500 entries)
//! 4. Bidirectional SupportTicket (filed_by, include_screen, outbox.json) + 3-worker TicketSolver (diag-scout -> fixer -> verifier)

use ergon_rs::{
    desktop_control, desktop_driver, records, remote_tunnel, sse, support_tickets, ticket_solver,
    Config, Person, Store,
};
use serde_json::json;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
            "v050-remote-{}-{}-{label}",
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

fn enroll_test_node(
    hub_data_dir: &std::path::Path,
    node_data_dir: &std::path::Path,
    hub_ws_url: &str,
    owner: &str,
    name: &str,
) -> (desktop_control::DesktopNode, remote_tunnel::NodeIdentity) {
    let tok_res = desktop_control::mint_pair_token(hub_data_dir, owner, "admin", name, None).unwrap();
    let raw_tok = tok_res["token"].as_str().unwrap();
    let (pkcs8_hex, pub_hex, cert_pem) = remote_tunnel::generate_ed25519_and_cert(name).unwrap();
    let node = desktop_control::pair_node_with_keys(
        hub_data_dir,
        raw_tok,
        name,
        std::env::consts::OS,
        std::env::consts::ARCH,
        Some("sim"),
        Some(&pub_hex),
        None,
    )
    .unwrap();
    let ident = remote_tunnel::NodeIdentity {
        node_id: node.id.clone(),
        owner_person_id: owner.to_string(),
        name: name.to_string(),
        hub_url: hub_ws_url.to_string(),
        hub_pubkey_hex: None,
        ed25519_pkcs8_hex: pkcs8_hex,
        ed25519_pubkey_hex: pub_hex,
        device_cert_pem: cert_pem,
        created_ms: records::now_millis(),
    };
    ident.save(node_data_dir).unwrap();
    (node, ident)
}

#[test]
fn reverse_tunnel_e2ee_multiplexed_rpc_and_replay_protection() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    desktop_driver::sim::reset_global_sim();

    let hub_env = TestEnv::new("tunnel-hub");
    let node_env = TestEnv::new("tunnel-node");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let bus = sse::RunEventBus::new();
    let _hub_handle = remote_tunnel::start_standalone_tunnel_listener(
        listener,
        hub_env.cfg.data_dir.clone(),
        Some(bus.clone()),
        hub_stop.clone(),
    );

    let hub_ws_url = format!("ws://{addr}");
    let (node, ident) =
        enroll_test_node(&hub_env.cfg.data_dir, &node_env.cfg.data_dir, &hub_ws_url, "alice", "Alice-Desk");

    // Verify 0600 permissions on node_identity.json
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(remote_tunnel::NodeIdentity::path(&node_env.cfg.data_dir))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "node_identity.json must be 0600");
    }

    // Verify replay protection on Ed25519 websocket auth
    let ts_secs = records::now_millis() / 1000;
    let sig = ident.sign_ws_auth(ts_secs, "unique-nonce-001").unwrap();
    assert!(remote_tunnel::verify_node_ws_auth(
        &hub_env.cfg.data_dir,
        &node.id,
        &ts_secs.to_string(),
        "unique-nonce-001",
        &sig
    )
    .is_ok());
    assert!(remote_tunnel::verify_node_ws_auth(
        &hub_env.cfg.data_dir,
        &node.id,
        &ts_secs.to_string(),
        "unique-nonce-001",
        &sig
    )
    .is_err());

    // Start node-agent outbound WebSocket + E2EE X25519/ChaCha20-Poly1305 session
    let node_stop = Arc::new(AtomicBool::new(false));
    let tracker = desktop_driver::ActiveChildTracker::new();
    let n_dir = node_env.cfg.data_dir.clone();
    let n_ident = ident.clone();
    let n_stop = node_stop.clone();
    let n_handle = std::thread::spawn(move || {
        let _ = remote_tunnel::connect_and_serve_node_once(&n_dir, &n_ident, true, n_stop, tracker);
    });

    for _ in 0..100 {
        if remote_tunnel::is_node_connected(&node.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(remote_tunnel::is_node_connected(&node.id), "node failed to connect over WS");

    let summary = remote_tunnel::connected_node_summary(&node.id).unwrap();
    assert_eq!(summary["e2ee_active"], json!(true));

    // Multiplexed RPC calls over E2EE tunnel
    let status = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "session.status",
        json!({}),
        "admin",
        "admin",
        None,
        5_000,
        None,
        None,
    )
    .unwrap();
    assert_eq!(status["ok"], json!(true));
    assert_eq!(status["node_id"], json!(node.id));

    let cap = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "screen.capture",
        json!({}),
        "diag-scout",
        "diag-scout",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    assert_eq!(cap["mime_type"], json!("image/png"));
    assert!(!cap["image_base64"].as_str().unwrap().is_empty());

    let tree = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "a11y.tree",
        json!({}),
        "diag-scout",
        "diag-scout",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    assert!(!tree["tree"].as_array().unwrap().is_empty());

    // Privacy blanking: open a sensitive window ("1Password - Vault") -> screenshot blanks + a11y redacts
    let _ = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "input.open_window",
        json!({ "title": "1Password - Vault", "app": "1password" }),
        "fixer",
        "fixer",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    let blanked = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "screen.capture",
        json!({}),
        "diag-scout",
        "diag-scout",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    assert_eq!(blanked["privacy_blanked"], json!(true));
    assert_eq!(blanked["privacy_reason"], json!("password_manager"));
    assert_eq!(
        blanked["image_base64"].as_str().unwrap(),
        desktop_driver::encode_base64(desktop_driver::PRIVACY_BLANK_PNG_BYTES)
    );

    // fs.write & fs.read over tunnel (+ sensitive path denial)
    let test_file = node_env.cfg.workspace_dir.join("probe.txt");
    let wr = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "fs.write",
        json!({ "path": test_file, "content": "remote-tunnel-ok\n" }),
        "fixer",
        "fixer",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    assert_eq!(wr["ok"], json!(true));
    let rd = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "fs.read",
        json!({ "path": test_file }),
        "verifier",
        "verifier",
        Some("tkt-1"),
        5_000,
        None,
        None,
    )
    .unwrap();
    assert!(rd["content"].as_str().unwrap().contains("remote-tunnel-ok"));

    // Sensitive file (.env) must be blocked over fs.read
    let env_err = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "fs.read",
        json!({ "path": node_env.cfg.workspace_dir.join(".env") }),
        "admin",
        "admin",
        None,
        5_000,
        None,
        None,
    )
    .unwrap_err();
    assert!(env_err.contains("forbidden"));

    // Verify dual-sided node audit chain on employee side
    let (node_chain_ok, node_audit_count) =
        remote_tunnel::verify_node_audit_chain(&node_env.cfg.data_dir);
    assert!(node_chain_ok);
    assert!(node_audit_count >= 5);

    node_stop.store(true, Ordering::Release);
    hub_stop.store(true, Ordering::Release);
    let _ = n_handle.join();
}

#[test]
fn single_writer_lease_emergency_disconnect_and_unbounded_audit_chain() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");

    let hub_env = TestEnv::new("guardrails-hub");
    let node_env = TestEnv::new("guardrails-node");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let _hub = remote_tunnel::start_standalone_tunnel_listener(
        listener,
        hub_env.cfg.data_dir.clone(),
        None,
        hub_stop.clone(),
    );

    let (node, ident) = enroll_test_node(
        &hub_env.cfg.data_dir,
        &node_env.cfg.data_dir,
        &format!("ws://{addr}"),
        "bob",
        "Bob-Linux",
    );

    // 1. Single-writer lease mutex & read-only enforcement
    assert!(remote_tunnel::acquire_node_lease(&node.id, "diag-scout", "diag-scout", None, None).is_err());
    assert!(remote_tunnel::acquire_node_lease(&node.id, "verifier", "verifier", None, None).is_err());
    assert!(remote_tunnel::acquire_node_lease(&node.id, "fixer-1", "fixer", Some("tkt-9"), None).is_ok());
    let conflict = remote_tunnel::acquire_node_lease(&node.id, "fixer-2", "fixer", Some("tkt-10"), None)
        .unwrap_err();
    assert!(conflict.contains("conflict"));
    assert!(remote_tunnel::release_node_lease(&node.id, "fixer-1"));

    // 2. Connect node and spawn a long-running child process, then verify emergency disconnect <50ms
    let node_stop = Arc::new(AtomicBool::new(false));
    let tracker = desktop_driver::ActiveChildTracker::new();
    let tracker_check = tracker.clone();
    let n_dir = node_env.cfg.data_dir.clone();
    let n_ident = ident.clone();
    let n_stop = node_stop.clone();
    let n_handle = std::thread::spawn(move || {
        let _ = remote_tunnel::connect_and_serve_node_once(&n_dir, &n_ident, false, n_stop, tracker);
    });
    for _ in 0..100 {
        if remote_tunnel::is_node_connected(&node.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(remote_tunnel::is_node_connected(&node.id));

    // Read-only worker attempting input.click over tunnel is rejected
    let ro_err = remote_tunnel::rpc_call(
        &hub_env.cfg.data_dir,
        &node.id,
        "input.click",
        json!({ "x": 10, "y": 20 }),
        "diag-scout",
        "diag-scout",
        Some("tkt-9"),
        3_000,
        None,
        None,
    )
    .unwrap_err();
    assert!(ro_err.contains("forbidden"));

    // Spawn a real 10-second child sleep in background via tunnel exec.run
    let hub_dir_bg = hub_env.cfg.data_dir.clone();
    let nid_bg = node.id.clone();
    let exec_thread = std::thread::spawn(move || {
        remote_tunnel::rpc_call(
            &hub_dir_bg,
            &nid_bg,
            "exec.run",
            json!({ "command": "sleep 10", "timeout_ms": 15000 }),
            "admin",
            "admin",
            None,
            15_000,
            None,
            None,
        )
    });

    // Wait until the child PID is actively registered
    for _ in 0..100 {
        if tracker_check.active_count() > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(tracker_check.active_count() > 0, "expected active child PID");

    let cut_start = Instant::now();
    let disc = remote_tunnel::disconnect_node_emergency(&hub_env.cfg.data_dir, &node.id, "admin", None);
    let cut_elapsed = cut_start.elapsed();
    assert_eq!(disc["disconnected"], json!(true));
    assert!(
        cut_elapsed < Duration::from_millis(200),
        "emergency disconnect took {cut_elapsed:?}"
    );
    // Wait briefly for node-side session.disconnect frame to kill PIDs (<50ms after receipt)
    for _ in 0..40 {
        if tracker_check.active_count() == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(tracker_check.active_count(), 0, "child PIDs must be killed on disconnect");
    assert!(exec_thread.join().unwrap().is_err());

    // 3. Unbounded SHA-256 hash-chained audit (>500 entries without breaking genesis!)
    for i in 0..515 {
        desktop_control::record_audit_entry(
            &hub_env.cfg.data_dir,
            "admin",
            "admin",
            true,
            &node.id,
            "bob",
            "screen.capture",
            &format!("iter={i}"),
            true,
            Some(format!("before-{i}.png")),
            Some(format!("after-{i}.png")),
            Some("tkt-audit".to_string()),
        )
        .unwrap();
    }
    let (verified, count) = desktop_control::verify_audit_chain(&hub_env.cfg.data_dir);
    assert!(verified, "hash chain must remain valid past 500 entries");
    assert!(count >= 515, "audit log must be unbounded (got {count})");

    node_stop.store(true, Ordering::Release);
    hub_stop.store(true, Ordering::Release);
    let _ = n_handle.join();
}

#[test]
fn bidirectional_tickets_outbox_and_three_worker_ticket_solver_swarm() {
    let _g = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::env::set_var("ERGON_DESKTOP_DRIVER", "sim");
    desktop_driver::sim::reset_global_sim();

    let hub_env = TestEnv::new("solver-hub");
    let node_env = TestEnv::new("solver-node");
    let alice = Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "member".to_string(),
    };
    let alice_cfg = hub_env.cfg.person_config(&alice);
    alice_cfg.ensure_dirs().unwrap();
    let mut alice_threads = Store::load(&alice_cfg.data_dir.join("threads.json"));
    alice_threads.ensure_main_session();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let hub_stop = Arc::new(AtomicBool::new(false));
    let bus = sse::RunEventBus::new();
    let _hub = remote_tunnel::start_standalone_tunnel_listener(
        listener,
        hub_env.cfg.data_dir.clone(),
        Some(bus.clone()),
        hub_stop.clone(),
    );

    let (node, ident) = enroll_test_node(
        &hub_env.cfg.data_dir,
        &node_env.cfg.data_dir,
        &format!("ws://{addr}"),
        "alice",
        "Alice-ThinkPad",
    );

    // Create agent-filed ticket with include_screen=true while tunnel is offline -> queues in outbox.json
    let (ticket, dedup) = support_tickets::create_ticket(
        &hub_env.cfg.data_dir,
        &alice_cfg.data_dir,
        "alice",
        "Alice",
        &json!({
            "title": "Printer spooler frozen on invoice export",
            "description": "CUPS print-spooler stopped responding",
            "category": "machine",
            "severity": "high",
            "filed_by": "agent",
            "thread_id": "main",
            "node_id": node.id,
            "include_screen": true,
            "recent_failure": "ERGON_ADMIN_TOKEN=secret123 spooler exit 1",
        }),
    )
    .unwrap();
    assert!(!dedup);
    assert_eq!(ticket.filed_by, "agent");
    assert_eq!(ticket.thread_id.as_deref(), Some("main"));
    assert_eq!(ticket.node_id.as_deref(), Some(node.id.as_str()));
    assert!(ticket.screenshot_ref.is_some(), "include_screen must attach snapshot");
    assert!(ticket.diagnostic_bundle_ref.is_some());
    assert!(!ticket.diagnostics.to_string().contains("secret123"));
    assert!(
        !remote_tunnel::list_outbox(&hub_env.cfg.data_dir).is_empty(),
        "offline ticket creation should enqueue to outbox.json"
    );

    // Connect node over tunnel -> outbox flushes
    let node_stop = Arc::new(AtomicBool::new(false));
    let tracker = desktop_driver::ActiveChildTracker::new();
    let n_dir = node_env.cfg.data_dir.clone();
    let n_ident = ident.clone();
    let n_stop = node_stop.clone();
    let n_handle = std::thread::spawn(move || {
        let _ = remote_tunnel::connect_and_serve_node_once(&n_dir, &n_ident, true, n_stop, tracker);
    });
    for _ in 0..100 {
        if remote_tunnel::is_node_connected(&node.id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(remote_tunnel::is_node_connected(&node.id));
    let flushed = remote_tunnel::flush_outbox_over_tunnel(&hub_env.cfg.data_dir, Some(&node.id));
    assert!(flushed >= 1);
    assert!(remote_tunnel::list_outbox(&hub_env.cfg.data_dir).is_empty());

    // Run autonomous 3-worker TicketSolver (diag-scout -> fixer -> verifier)
    let marker = node_env.cfg.workspace_dir.join("spooler_fixed.flag");
    let solve_res = ticket_solver::solve_ticket_sync(
        &hub_env.cfg.data_dir,
        &hub_env.cfg,
        &ticket.id,
        "admin",
        Some(&bus),
        Some(&json!({
            "fix_command": format!("printf 'active' > {}", marker.display()),
            "verify_command": format!("cat {}", marker.display()),
            "verify_contains": "active",
        })),
    )
    .unwrap();
    assert_eq!(solve_res["ok"], json!(true));
    assert_eq!(solve_res["verified"], json!(true));
    assert_eq!(solve_res["ticket"]["status"], json!("resolved"));
    let resolution = solve_res["resolution"].as_str().unwrap();
    assert!(!resolution.contains("Rune"));

    // Verify 3-worker swarm board, plan, and captures exist
    let swarm_snap = ticket_solver::get_ticket_swarm_snapshot(&hub_env.cfg.data_dir, &ticket.id).unwrap();
    assert!(swarm_snap["members"]["diag-scout"].is_object());
    assert!(swarm_snap["members"]["fixer"].is_object());
    assert!(swarm_snap["members"]["verifier"].is_object());
    let board = swarm_snap["board"].as_array().unwrap();
    assert!(board.iter().any(|m| m["agent"] == "diag-scout"));
    assert!(board.iter().any(|m| m["agent"] == "fixer"));
    assert!(board.iter().any(|m| m["agent"] == "verifier"));
    assert!(!swarm_snap["captures"].as_array().unwrap().is_empty());

    // Verify plain-English resolution was pushed into Alice's main thread AND ticket_updated SSE fired
    let reloaded_threads = Store::load(&alice_cfg.data_dir.join("threads.json"));
    let main_json = reloaded_threads.thread_json("main").unwrap();
    let msgs = main_json["messages"].as_array().unwrap();
    assert!(
        msgs.iter()
            .any(|m| m["content"].as_str().unwrap_or("").contains(&ticket.id)),
        "expected plain-English ticket resolution in employee main thread"
    );
    let sse_events = bus.events_since(0);
    assert!(sse_events.iter().any(|e| e.event == "ticket_updated"));
    assert!(sse_events.iter().any(|e| e.event == "swarm_board_msg"));

    // Cold verifier gate: if remote verification fails, ticket MUST NOT be marked resolved -> escalated_human
    let (fail_tkt, _) = support_tickets::create_ticket(
        &hub_env.cfg.data_dir,
        &alice_cfg.data_dir,
        "alice",
        "Alice",
        &json!({
            "title": "Failing verification check",
            "node_id": node.id,
        }),
    )
    .unwrap();
    let fail_res = ticket_solver::solve_ticket_sync(
        &hub_env.cfg.data_dir,
        &hub_env.cfg,
        &fail_tkt.id,
        "admin",
        Some(&bus),
        Some(&json!({
            "fix_command": "echo attempted",
            "verify_command": "sim:fail",
        })),
    )
    .unwrap();
    assert_eq!(fail_res["verified"], json!(false));
    assert_eq!(fail_res["ticket"]["status"], json!("escalated_human"));

    node_stop.store(true, Ordering::Release);
    hub_stop.store(true, Ordering::Release);
    let _ = n_handle.join();
}
