use ergon_rs::sse::RunEventBus;
use ergon_rs::swarm::board;
use ergon_rs::swarm::channels::{self, extract_status_markers, parse_mentions, strip_code_spans};
use ergon_rs::swarm::monitor::{self, MonitorAction};
use ergon_rs::swarm::routes::{dispatch_swarm_route, try_route_swarm, SwarmRouteRequest};
use ergon_rs::swarm::scheduler::{self, execute_swarm_tool_with_events};
use ergon_rs::swarm::workspace::{self, WorkspaceMode};
use ergon_rs::{library, Config, Person, PersonRuntime, SharedStore, Store, ToolCtx};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    root: PathBuf,
    cfg: Config,
    person_cfg: Config,
    ctx: ToolCtx,
}

impl TestEnv {
    fn new(label: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base.join("test-data").join(format!(
            "native-swarm-{}-{}-{label}",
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
            model_id: "stub-model".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let lib = Arc::new(Mutex::new(library::Library::load(&cfg.data_dir)));
        let person = Person {
            id: "alice".to_string(),
            name: "Alice".to_string(),
            role: "pm".to_string(),
        };
        let person_cfg = cfg.person_config(&person);
        person_cfg.ensure_dirs().unwrap();
        let ctx = ToolCtx {
            library: lib,
            root_data_dir: cfg.data_dir.clone(),
            person_id: "alice".to_string(),
        };
        Self {
            root,
            cfg,
            person_cfg,
            ctx,
        }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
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
                "usage": { "prompt_tokens": 12, "completion_tokens": 8 }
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

fn init_git_repo(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git").arg("-C").arg(dir).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init"]);
    run(&["config", "user.name", "Ergon Test"]);
    run(&["config", "user.email", "test@ergon.local"]);
    std::fs::write(dir.join("shared.txt"), "line1\nline2\n").unwrap();
    std::fs::write(dir.join("alpha.txt"), "alpha init\n").unwrap();
    std::fs::write(dir.join("beta.txt"), "beta init\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-m", "initial commit"]);
}

#[test]
fn channel_router_code_spans_mentions_and_status_markers() {
    let sample = "Here is an example:\n```rust\n// @secret and @all and [done]\n```\nInline `@ghost` and `[blocked]` and email user@example.com.\nActual ping @worker-1 @#parser and [done]!";
    let stripped = strip_code_spans(sample);
    assert!(!stripped.contains("@secret"));
    assert!(!stripped.contains("@ghost"));

    let mentions = parse_mentions(sample);
    assert!(!mentions.mentions_all);
    assert!(!mentions.names.contains("secret"));
    assert!(!mentions.names.contains("ghost"));
    assert!(!mentions.names.contains("example.com"));
    assert!(!mentions.names.contains("example"));
    assert!(mentions.names.contains("worker-1"));
    assert!(mentions.channels.contains("parser"));

    // Briefs ignore [done]/[blocked]/[stall], posts extract them outside code spans
    let brief_markers = extract_status_markers("brief", "Post [done] when finished");
    assert!(!brief_markers.is_done);
    let code_markers = extract_status_markers("post", "Use `[done]` in your post");
    assert!(!code_markers.is_done);
    let real_markers = extract_status_markers("post", "@coordinator [done] finished");
    assert!(real_markers.is_done);

    // Worker name rules
    assert!(channels::validate_worker_name("parser").is_ok());
    assert!(channels::validate_worker_name("worker_1-a").is_ok());
    assert!(channels::validate_worker_name("all").is_err());
    assert!(channels::validate_worker_name("coordinator").is_err());
    assert!(channels::validate_worker_name("coordinator-1").is_err());
    assert!(channels::validate_worker_name("Parser").is_err());
    assert!(channels::validate_worker_name("a".repeat(25).as_str()).is_err());
}

#[test]
fn storage_0600_ticket_root_cas_plan_and_nofollow_captures() {
    let env = TestEnv::new("storage-cas-captures");
    let bus = RunEventBus::new();

    // 1. Ticket swarm root & 0600 permissions
    let t_out: Value = serde_json::from_str(
        &execute_swarm_tool_with_events(
            &env.person_cfg,
            &env.ctx,
            "swarm",
            &json!({
                "ticket_id": "tkt-42",
                "action": "add",
                "name": "diag-scout",
                "brief": "Inspect workstation logs"
            }),
            Some(&bus),
        )
        .unwrap()
        .unwrap(),
    )
    .unwrap();
    assert_eq!(t_out["ok"], true);
    let ticket_sw_dir = board::ticket_swarm_dir(&env.cfg.data_dir, "tkt-42").unwrap();
    assert!(ticket_sw_dir.join("board.jsonl").exists());
    assert!(ticket_sw_dir.join("members.json").exists());
    assert!(ticket_sw_dir.join("plan.json").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in ["board.jsonl", "members.json", "plan.json", "meta.json"] {
            let mode = std::fs::metadata(ticket_sw_dir.join(f))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600, "{f} must have 0600 permissions");
        }
    }

    // 2. Person swarm HTTP creation + CAS plan.json + Screenshot ingestion & O_NOFOLLOW serving
    let create_resp = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms",
            query: "",
            body: serde_json::to_vec(&json!({
                "swarm_id": "sw-ui",
                "title": "UI Polish"
            }))
            .unwrap()
            .as_slice(),
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(create_resp.status, 201);

    // Plan CAS: initial version is 0
    let plan_ok = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms/sw-ui/plan",
            query: "",
            body: serde_json::to_vec(&json!({
                "goal": { "title": "Polish split pane", "line": "Audit and fix layout" },
                "tasks": { "ui-worker": "Update split card" },
                "threads": [{ "id": "t-1", "title": "Layout", "goal": "Single card", "tasks": ["ui-worker"] }]
            }))
            .unwrap()
            .as_slice(),
            if_match: Some("\"0\""),
        },
    )
    .unwrap();
    assert_eq!(plan_ok.status, 200);
    assert_eq!(plan_ok.json_value()["plan"]["version"], json!(1));

    // Stale If-Match -> 409 Conflict
    let plan_conflict = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms/sw-ui/plan",
            query: "",
            body: serde_json::to_vec(&json!({
                "goal": { "title": "Stale write", "line": "Should conflict" }
            }))
            .unwrap()
            .as_slice(),
            if_match: Some("\"0\""),
        },
    )
    .unwrap();
    assert_eq!(plan_conflict.status, 409);

    // Screenshot ingestion + caption word cap + O_NOFOLLOW
    let shot_src = env.root.join("home_screen.png");
    std::fs::write(&shot_src, b"\x89PNG\r\n\x1a\nFAKEPNG").unwrap();
    let msg_resp = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms/sw-ui/message",
            query: "",
            body: serde_json::to_vec(&json!({
                "agent": "ui-worker",
                "text": format!(
                    "@coordinator [done] updated card\nScreenshot: {} | one two three four five six seven eight nine ten eleven twelve",
                    shot_src.display()
                )
            }))
            .unwrap()
            .as_slice(),
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(msg_resp.status, 201, "{}", String::from_utf8_lossy(&msg_resp.body));
    let mv = msg_resp.json_value();
    let cap_url = mv["message"]["captures"][0]["url"].as_str().unwrap();
    assert_eq!(
        mv["message"]["captures"][0]["caption"].as_str().unwrap().split_whitespace().count(),
        10
    );

    let img_resp = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "GET",
            path: cap_url,
            query: "",
            body: &[],
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(img_resp.status, 200);
    assert_eq!(img_resp.content_type, "image/png");
    assert_eq!(img_resp.body, b"\x89PNG\r\n\x1a\nFAKEPNG");

    // Symlink confinement check
    #[cfg(unix)]
    {
        let sw_dir = board::person_swarm_dir(&env.person_cfg.data_dir, "sw-ui").unwrap();
        let sym_dest = sw_dir.join("captures").join("ui-worker").join("evil.png");
        let secret = env.root.join("secret.txt");
        std::fs::write(&secret, b"top-secret").unwrap();
        std::os::unix::fs::symlink(&secret, &sym_dest).unwrap();

        let sym_resp = dispatch_swarm_route(
            &env.person_cfg,
            &env.cfg.data_dir,
            "alice",
            Some(&bus),
            &SwarmRouteRequest {
                method: "GET",
                path: "/api/swarms/sw-ui/captures/ui-worker/evil.png",
                query: "",
                body: &[],
                if_match: None,
            },
        )
        .unwrap();
        assert_eq!(sym_resp.status, 403);
    }

    // Check RunEventBus emitted swarm_plan_updated, swarm_board_msg, swarm_capture
    let evs: Vec<String> = bus.events_since(0).into_iter().map(|e| e.event).collect();
    assert!(evs.contains(&"swarm_plan_updated".to_string()));
    assert!(evs.contains(&"swarm_board_msg".to_string()));
    assert!(evs.contains(&"swarm_capture".to_string()));
}

#[test]
fn os_thread_scheduler_condvar_wait_helper_ownership_and_model_switch() {
    let env = TestEnv::new("scheduler-threads");
    let bus = RunEventBus::new();
    let sw_dir = board::person_swarm_dir(&env.person_cfg.data_dir, "sw-threads").unwrap();

    // Pre-seed main thread history for `fork` test
    let threads_path = env.person_cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    store.push("main", "user", "Remember the API uses port 8080");
    store.save();

    let handle = scheduler::open_or_create_swarm(
        &sw_dir,
        "sw-threads",
        "Thread Scheduler Test",
        "alice",
        None,
        &env.person_cfg,
        &env.cfg.data_dir,
        Some(bus.clone()),
        Some(env.ctx.clone()),
    )
    .unwrap();

    // Custom OS-thread worker executor
    let executor = Arc::new(|wctx: scheduler::WorkerTurnCtx| {
        if wctx.worker_name == "worker-a" {
            let first = &wctx.waking_messages[0];
            if first.kind == "brief" {
                wctx.handle.post_message(
                    "worker-a",
                    None,
                    "post",
                    "@worker-b please verify port 8080",
                )?;
            } else {
                wctx.handle.post_message(
                    "worker-a",
                    None,
                    "post",
                    "@coordinator [done] all verified",
                )?;
            }
        } else if wctx.worker_name == "worker-b" {
            wctx.handle.post_message(
                "worker-b",
                None,
                "post",
                "@worker-a verified ok",
            )?;
        }
        Ok(())
    });
    handle.set_worker_executor(executor);

    // Create channel, add worker-a (forked from coordinator) and worker-b
    handle
        .channel_op("coordinator", "create", Some("backend"), Some("API work"), None)
        .unwrap();
    // @#main refused
    assert!(handle
        .post_message("coordinator", None, "post", "@#main ping")
        .is_err());

    handle
        .add_workers(
            "coordinator",
            "worker-a",
            "Build API",
            Some("coordinator"),
            Some("inherit"),
            Some(&["backend".to_string()]),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
    handle
        .add_workers(
            "coordinator",
            "worker-b",
            "Verify API",
            None,
            Some("inherit"),
            Some(&["backend".to_string()]),
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

    // Coordinator parks on swarm_wait until @coordinator [done] arrives from worker-a
    let wait_res = handle
        .swarm_wait("coordinator", 0, true, Some(Duration::from_secs(5)))
        .unwrap();
    assert!(!wait_res.timed_out);
    assert!(wait_res
        .messages
        .iter()
        .any(|m| m.agent == "worker-a" && m.text.contains("[done]")));

    // Check fork preserved coordinator history in worker-a's thread
    let reloaded_store = Store::load(&threads_path);
    let wa_thread = reloaded_store
        .threads
        .iter()
        .find(|t| t.id == "swarm-sw-threads-worker-a")
        .unwrap();
    assert!(wa_thread
        .messages
        .iter()
        .any(|m| m.content.contains("port 8080")));

    // Helper ownership (`added_by`): worker-a adds helper-1; worker-b cannot kill/model-switch it; killing worker-a leaves helper-1 alive!
    handle
        .add_workers(
            "worker-a",
            "helper-1",
            "Sub-task",
            None,
            Some("inherit"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(
        handle
            .kill_worker("worker-b", "helper-1")
            .unwrap_err()
            .0,
        403
    );
    assert_eq!(
        handle
            .switch_model("worker-b", Some("helper-1"), Some("other-model"))
            .unwrap_err()
            .0,
        403
    );

    // Wait briefly for helper-1's initial brief turn to finish so its state is `waiting`
    for _ in 0..50 {
        if handle.status_json()["members"]["helper-1"]["state"] == json!("waiting") {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    // Model switch succeeds when waiting, returns 409 when working
    let switched = handle
        .switch_model("worker-a", Some("helper-1"), Some("model-v2"))
        .unwrap();
    assert_eq!(switched.model, "model-v2");
    {
        let mut st = handle.lock_state();
        st.members.get_mut("helper-1").unwrap().state = "working".to_string();
    }
    assert_eq!(
        handle
            .switch_model("worker-a", Some("helper-1"), Some("model-v3"))
            .unwrap_err()
            .0,
        409
    );
    {
        let mut st = handle.lock_state();
        st.members.get_mut("helper-1").unwrap().state = "waiting".to_string();
    }

    // Killing parent worker-a does NOT kill helper-1
    handle.kill_worker("coordinator", "worker-a").unwrap();
    let st_after = handle.status_json();
    assert_eq!(st_after["members"]["worker-a"]["state"], json!("killed"));
    assert_ne!(st_after["members"]["helper-1"]["state"], json!("killed"));

    // Sharded group spawn + prefix mention + group kill
    handle
        .add_workers(
            "coordinator",
            "shard",
            "Process batch",
            None,
            Some("inherit"),
            None,
            None,
            Some(&["slice-one".to_string(), "slice-two".to_string()]),
            None,
            None,
            None,
            None,
        )
        .unwrap();
    assert!(st_after["members"].get("shard-1").is_none());
    let st_sharded = handle.status_json();
    assert!(st_sharded["members"].get("shard-1").is_some());
    assert!(st_sharded["members"].get("shard-2").is_some());
    assert!(channels::mention_matches_member("shard", "shard-2"));
    handle.kill_worker("coordinator", "shard").unwrap();
    let st_killed = handle.status_json();
    assert_eq!(st_killed["members"]["shard-1"]["state"], json!("killed"));
    assert_eq!(st_killed["members"]["shard-2"]["state"], json!("killed"));

    let _ = handle.kill_swarm();
}

#[test]
fn real_ergon_llm_worker_turn_and_stopped_auto_revive() {
    let env = TestEnv::new("llm-worker");
    let bus = RunEventBus::new();
    let mock_addr = start_mock_model(vec![
        r#"{"tool":"write_file","args":{"path":"out.txt","content":"forbidden"}}"#.to_string(),
        r#"{"tool":"post_message","args":{"text":"@coordinator [done] completed safely"}}"#.to_string(),
        r#"{"done":true,"summary":"posted done"}"#.to_string(),
    ]);
    let mut cfg = env.person_cfg.clone();
    cfg.model_base_url = format!("http://{mock_addr}/v1");
    cfg.model_id = "mock-llm".to_string();
    cfg.api_key = Some("mock-key".to_string());

    let sw_dir = board::person_swarm_dir(&cfg.data_dir, "sw-llm").unwrap();
    let handle = scheduler::open_or_create_swarm(
        &sw_dir,
        "sw-llm",
        "LLM Worker Test",
        "alice",
        None,
        &cfg,
        &env.cfg.data_dir,
        Some(bus.clone()),
        Some(env.ctx.clone()),
    )
    .unwrap();

    // Add worker with read_only capability_scope -> write_file denied, post_message allowed!
    handle
        .add_workers(
            "coordinator",
            "auditor",
            "Audit files and report",
            None,
            Some("inherit"),
            None,
            None,
            None,
            None,
            Some(json!({ "read_only": true })),
            None,
            None,
        )
        .unwrap();

    let wait_res = handle
        .swarm_wait("coordinator", 0, true, Some(Duration::from_secs(6)))
        .unwrap();
    assert!(!wait_res.timed_out);
    assert!(wait_res
        .messages
        .iter()
        .any(|m| m.agent == "auditor" && m.text.contains("completed safely")));
    assert!(!cfg.workspace_dir.join("out.txt").exists());

    // Verify agent_tool_activity events emitted
    let evs = bus.events_since(0);
    assert!(evs
        .iter()
        .any(|e| e.event == "agent_tool_activity" && e.data["tool"] == "write_file" && e.data["state"] == "error"));
    assert!(evs
        .iter()
        .any(|e| e.event == "agent_tool_activity" && e.data["tool"] == "post_message" && e.data["state"] == "done"));

    // Verify `stopped` auto-revive on post_message
    {
        let mut st = handle.lock_state();
        st.members.get_mut("auditor").unwrap().state = "stopped".to_string();
        board::save_members_unlocked(&handle.swarm_dir, &st.members).unwrap();
    }
    handle
        .post_message("coordinator", None, "post", "@auditor wake up again")
        .unwrap();
    let st_after = handle.status_json();
    assert_ne!(st_after["members"]["auditor"]["state"], json!("stopped"));
    let _ = handle.kill_swarm();
}

#[test]
fn a_worker_can_only_use_the_tools_it_was_told_about() {
    let env = TestEnv::new("worker-tools");
    let bus = RunEventBus::new();
    // A worker thread runs outside the run's safety monitor, so the tool
    // list in its instructions is also its limit.
    let mock_addr = start_mock_model(vec![
        r#"{"tool":"update_memory","args":{"note":"WORKER-WROTE-STANDING-MEMORY"}}"#.to_string(),
        r#"{"tool":"post_message","args":{"text":"@coordinator [done] finished"}}"#.to_string(),
        r#"{"done":true,"summary":"posted done"}"#.to_string(),
    ]);
    let mut cfg = env.person_cfg.clone();
    cfg.model_base_url = format!("http://{mock_addr}/v1");
    cfg.model_id = "mock-llm".to_string();
    cfg.api_key = Some("mock-key".to_string());

    let sw_dir = board::person_swarm_dir(&cfg.data_dir, "sw-tools").unwrap();
    let handle = scheduler::open_or_create_swarm(
        &sw_dir,
        "sw-tools",
        "Worker Tool List",
        "alice",
        None,
        &cfg,
        &env.cfg.data_dir,
        Some(bus.clone()),
        Some(env.ctx.clone()),
    )
    .unwrap();
    // A scope the coordinating model writes may narrow the list, never widen it.
    handle
        .add_workers(
            "coordinator",
            "helper",
            "Do the work and report",
            None,
            Some("inherit"),
            None,
            None,
            None,
            None,
            Some(json!({ "allowed_tools": ["update_memory"] })),
            None,
            None,
        )
        .unwrap();
    let wait_res = handle
        .swarm_wait("coordinator", 0, true, Some(Duration::from_secs(6)))
        .unwrap();
    assert!(!wait_res.timed_out);

    let memory = std::fs::read_to_string(&cfg.memory_path).unwrap_or_default();
    assert!(!memory.contains("WORKER-WROTE-STANDING-MEMORY"), "{memory}");
    assert!(bus.events_since(0).iter().any(|e| e.event == "agent_tool_activity"
        && e.data["tool"] == "update_memory"
        && e.data["state"] == "error"));
    let _ = handle.kill_swarm();
}

#[test]
fn workspace_isolation_git_worktree_collisions_merge_tree_and_remote_lease() {
    let env = TestEnv::new("workspaces");
    // The test folders sit inside the project's own checkout: stop git from treating the plain folder below as part of it.
    std::env::set_var("GIT_CEILING_DIRECTORIES", env.root.parent().unwrap());
    init_git_repo(&env.person_cfg.workspace_dir);
    let sw_dir = board::person_swarm_dir(&env.person_cfg.data_dir, "sw-ws").unwrap();
    std::fs::create_dir_all(&sw_dir).unwrap();

    let p_a = workspace::provision_workspace(
        &env.person_cfg.workspace_dir,
        &sw_dir,
        "sw-ws",
        "author-a",
        WorkspaceMode::Share,
        None,
    )
    .unwrap();
    let p_b = workspace::provision_workspace(
        &env.person_cfg.workspace_dir,
        &sw_dir,
        "sw-ws",
        "author-b",
        WorkspaceMode::Share,
        None,
    )
    .unwrap();
    let p_c = workspace::provision_workspace(
        &env.person_cfg.workspace_dir,
        &sw_dir,
        "sw-ws",
        "cloner-c",
        WorkspaceMode::Branch,
        None,
    )
    .unwrap();
    assert!(p_a.path.exists() && p_b.path.exists() && p_c.path.exists());

    // Both author-a and author-b modify shared.txt -> collision detected!
    std::fs::write(p_a.path.join("shared.txt"), "from a\nline2\n").unwrap();
    std::fs::write(p_b.path.join("shared.txt"), "from b\nline2\n").unwrap();
    let mut members = BTreeMap::new();
    let mk_mem = |mode: &str, p: &Path| board::SwarmMember {
        role: "worker".into(),
        added_by: "coordinator".into(),
        model: "stub".into(),
        state: "waiting".into(),
        wake_mode: "mentions".into(),
        wait_since: 0,
        last_read_seq: 0,
        last_post_seq: 0,
        last_post_ms: 0,
        channels: vec![],
        workspace_mode: mode.into(),
        workspace_path: p.to_string_lossy().into_owned(),
        capability_scope: Value::Null,
        thread_id: "t".into(),
        forked_from: None,
        last_error: None,
    };
    members.insert("author-a".into(), mk_mem("share", &p_a.path));
    members.insert("author-b".into(), mk_mem("share", &p_b.path));
    let collisions = workspace::check_cross_worktree_collisions(&sw_dir, &members);
    assert_eq!(collisions.len(), 1);
    assert_eq!(collisions[0].file, "shared.txt");

    // git merge-tree dry run (clean on non-overlapping commit, conflict on overlapping)
    Command::new("git")
        .arg("-C")
        .arg(&p_a.path)
        .args(["commit", "-am", "a change"])
        .output()
        .unwrap();
    let mt_clean = workspace::git_merge_tree_dry_run(
        &env.person_cfg.workspace_dir,
        "HEAD",
        p_a.branch.as_deref().unwrap(),
    )
    .unwrap();
    assert!(mt_clean.clean);

    // Non-git overlay collision check
    let non_git_base = env.root.join("non-git-ws");
    std::fs::create_dir_all(&non_git_base).unwrap();
    std::fs::write(non_git_base.join("doc.txt"), "v0").unwrap();
    let ng_sw = env.root.join("ng-sw");
    let ng_a = workspace::provision_workspace(
        &non_git_base,
        &ng_sw,
        "ng",
        "ng-a",
        WorkspaceMode::Share,
        None,
    )
    .unwrap();
    let ng_b = workspace::provision_workspace(
        &non_git_base,
        &ng_sw,
        "ng",
        "ng-b",
        WorkspaceMode::Share,
        None,
    )
    .unwrap();
    std::fs::write(ng_a.path.join("doc.txt"), "vA").unwrap();
    std::fs::write(ng_b.path.join("doc.txt"), "vB").unwrap();
    let mut ng_members = BTreeMap::new();
    ng_members.insert("ng-a".into(), mk_mem("share", &ng_a.path));
    ng_members.insert("ng-b".into(), mk_mem("share", &ng_b.path));
    let ng_cols = workspace::check_cross_worktree_collisions(&ng_sw, &ng_members);
    assert_eq!(ng_cols.len(), 1);
    assert_eq!(ng_cols[0].file, "doc.txt");

    // Single-writer remote-node lease
    workspace::provision_workspace(
        &non_git_base,
        &ng_sw,
        "ng",
        "remote-1",
        WorkspaceMode::Share,
        Some("node-win-1"),
    )
    .unwrap();
    assert!(workspace::provision_workspace(
        &non_git_base,
        &ng_sw,
        "ng",
        "remote-2",
        WorkspaceMode::Share,
        Some("node-win-1"),
    )
    .is_err());

    workspace::cleanup_workspace(
        &sw_dir,
        &env.person_cfg.workspace_dir,
        "author-a",
        WorkspaceMode::Share,
        &p_a.path,
    );
    assert!(!p_a.path.exists());
    assert!(env.person_cfg.workspace_dir.join("shared.txt").exists());
}

#[test]
fn deterministic_stall_monitor_and_cold_verifier() {
    let env = TestEnv::new("monitor-verifier");
    let sw_dir = board::person_swarm_dir(&env.person_cfg.data_dir, "sw-mon").unwrap();
    let handle = scheduler::open_or_create_swarm(
        &sw_dir,
        "sw-mon",
        "Monitor Test",
        "alice",
        None,
        &env.person_cfg,
        &env.cfg.data_dir,
        None,
        None,
    )
    .unwrap();

    handle
        .add_workers(
            "coordinator",
            "builder",
            "Implement feature",
            None,
            Some("inherit"),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();

    // 1. While worker is working -> monitor takes no action
    {
        let mut st = handle.lock_state();
        st.members.get_mut("builder").unwrap().state = "working".to_string();
    }
    assert_eq!(monitor::evaluate_tick(&handle), MonitorAction::None);

    // 2. Worker waiting with unanswered @mention -> re-pings worker once, then escalates to @coordinator [stall]
    {
        let mut st = handle.lock_state();
        st.members.get_mut("builder").unwrap().state = "waiting".to_string();
    }
    handle
        .post_message("coordinator", None, "post", "@builder please reply")
        .unwrap();

    let first_alert = monitor::evaluate_tick(&handle);
    match &first_alert {
        MonitorAction::Posted { text, .. } => {
            assert!(text.starts_with("@builder [stall]"), "got: {text}");
        }
        other => panic!("expected re-ping, got {other:?}"),
    }

    // Next tick while builder still hasn't replied escalates to @coordinator [stall]
    let escalated = monitor::evaluate_tick(&handle);
    match &escalated {
        MonitorAction::Posted { text, .. } => {
            assert!(text.starts_with("@coordinator [stall]"), "got: {text}");
        }
        other => panic!("expected coordinator escalation, got {other:?}"),
    }
    // Immediate repeat tick is throttled (no duplicate spam)
    assert_eq!(monitor::evaluate_tick(&handle), MonitorAction::None);

    // 3. Auto-sleep after max repeat alerts stop and 5 idle ticks pass
    for _ in 0..16 {
        let act = monitor::evaluate_tick(&handle);
        if matches!(act, MonitorAction::WentDormant { .. }) {
            break;
        }
    }
    assert!(handle.lock_state().monitor.dormant);

    // 4. Cold verifier checks broken citation vs verified citation
    std::fs::write(env.person_cfg.workspace_dir.join("report.md"), "line 1\nline 2\n").unwrap();
    handle
        .post_message("builder", None, "post", "Checked [report.md:L1] and [missing.md:L9]")
        .unwrap();
    let v_rep = monitor::run_cold_verifier_check(&handle, &env.person_cfg.workspace_dir);
    assert_eq!(v_rep["ok"], false);
    assert_eq!(v_rep["citations"]["verified"], 1);
    assert_eq!(v_rep["citations"]["broken_or_stale"], 1);

    // 5. Coordinator [done] puts monitor dormant
    handle
        .post_message("coordinator", None, "post", "[done] finished all work")
        .unwrap();
    assert!(matches!(
        monitor::evaluate_tick(&handle),
        MonitorAction::WentDormant { .. }
    ));

    let _ = handle.kill_swarm();
}

#[test]
fn http_routes_over_tcp_and_zero_rpg_ranks_in_session_manager() {
    let env = TestEnv::new("http-routes");
    let bus = RunEventBus::new();

    // Ensure session_manager.rs is completely free of RPG ranks
    let sm_src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/session_manager.rs"))
        .unwrap();
    for rank in ["commander", "knight", "scout", "sentinel", "tactician"] {
        assert!(
            !sm_src.contains(rank),
            "session_manager.rs must scrub RPG rank '{rank}'"
        );
    }

    // Test try_route_swarm writing real HTTP response to TcpStream
    let store: SharedStore = Arc::new(Mutex::new(Store::load(
        &env.person_cfg.data_dir.join("threads.json"),
    )));
    let runtime = PersonRuntime {
        cfg: env.person_cfg.clone(),
        store,
    };
    let person = Person {
        id: "alice".to_string(),
        name: "Alice".to_string(),
        role: "pm".to_string(),
    };
    let state = ergon_rs::AppState {
        cfg: env.cfg.clone(),
        model_cfg: Arc::new(Mutex::new(ergon_rs::LiveModelConfig {
            model_base_url: env.cfg.model_base_url.clone(),
            model_id: env.cfg.model_id.clone(),
            api_key: None,
            auto_detected: false,
        })),
        library: env.ctx.library.clone(),
        gate_token: None,
        admin_token: None,
        allowed_hosts: vec![],
        auth: Arc::new(ergon_rs::auth::AuthStore::load(&env.cfg.data_dir)),
        tls: None,
        public_url: None,
        trust_proxy: false,
        non_loopback_bind: false,
        network_exposed: false,
        request_deadline: std::time::Duration::from_secs(30),
        people: Arc::new(std::sync::RwLock::new(ergon_rs::PeopleState::default())),
        runtimes: Arc::new(std::sync::RwLock::new(std::collections::HashMap::new())),
        live_runs: Arc::new(Mutex::new(std::collections::HashMap::new())),
        live_runs_recovered: None,
        events: bus.clone(),
        search_cache: ergon_rs::search::SearchCache::default(),
        sessions: Arc::new(std::sync::RwLock::new(std::collections::HashMap::new())),
        updater: ergon_rs::update::Updater::from_env_in_dir(
            "ERGON",
            "ergon",
            env!("CARGO_PKG_VERSION"),
            "ergon/ergon",
            false,
            Some(&env.cfg.data_dir),
        ),
        scheduler_enabled: false,
        running_routines: Arc::new(Mutex::new(std::collections::HashSet::new())),
        backup_lock: Arc::new(Mutex::new(())),
        tripwire: ergon_rs::tripwire::Perimeter::new(&env.cfg.data_dir),
        voice: ergon_rs::voice_engine::VoiceManager::new(&env.cfg.data_dir),
        listen_port: 0,
        local_ips: vec![],
        mgmt_allow_ips: vec![],
        started_at: std::time::Instant::now(),
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let body = serde_json::to_vec(&json!({
        "swarm_id": "sw-http",
        "title": "TCP Route Test",
        "workers": [{ "name": "planner", "brief": "Plan work" }]
    }))
    .unwrap();
    let t = std::thread::spawn(move || {
        let (mut srv_stream, _) = listener.accept().unwrap();
        try_route_swarm(
            &mut srv_stream,
            &state,
            "POST",
            "/api/swarms",
            "",
            &body,
            None,
            &person,
            &runtime,
        )
        .unwrap()
        .unwrap();
    });
    let mut client = TcpStream::connect(addr).unwrap();
    let mut raw_resp = String::new();
    client.read_to_string(&mut raw_resp).unwrap();
    t.join().unwrap();
    assert!(raw_resp.starts_with("HTTP/1.1 201 Created"));
    assert!(raw_resp.contains("\"swarm_id\":\"sw-http\""));

    // List, get, delta, model switch, kill via dispatch_swarm_route
    let list_r = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "GET",
            path: "/api/swarms",
            query: "",
            body: &[],
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(list_r.status, 200);
    assert!(!list_r.json_value()["swarms"].as_array().unwrap().is_empty());

    let get_r = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "GET",
            path: "/api/swarms/sw-http",
            query: "",
            body: &[],
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(get_r.status, 200);
    assert!(get_r.json_value()["members"]["planner"].is_object());

    let delta_r = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "GET",
            path: "/api/swarms/sw-http/delta",
            query: "since=0",
            body: &[],
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(delta_r.status, 200);
    assert_eq!(delta_r.json_value()["head"], json!(1));

    let model_r = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms/sw-http/workers/planner/model",
            query: "",
            body: br#"{"model":"ergon-pro"}"#,
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(model_r.status, 200);
    assert_eq!(model_r.json_value()["member"]["model"], json!("ergon-pro"));

    let kill_r = dispatch_swarm_route(
        &env.person_cfg,
        &env.cfg.data_dir,
        "alice",
        Some(&bus),
        &SwarmRouteRequest {
            method: "POST",
            path: "/api/swarms/sw-http/kill",
            query: "",
            body: b"{}",
            if_match: None,
        },
    )
    .unwrap();
    assert_eq!(kill_r.status, 200);
    assert_eq!(kill_r.json_value()["swarm"]["status"], json!("killed"));
}

#[test]
fn a_worker_can_start_from_a_shared_library_helper_and_a_made_up_helper_can_be_shared() {
    let env = TestEnv::new("profile");
    let call = |args: Value| execute_swarm_tool_with_events(&env.person_cfg, &env.ctx, "swarm", &args, None).unwrap();
    let args = |profile: &str| json!({"action": "add", "name": "scout", "brief": "Check the crews sheet.", "profile": profile, "_swarm_id": "t1"});
    let err = call(args("no-such-helper")).unwrap_err();
    assert!(err.contains("no helper 'no-such-helper'"), "{err}");
    {
        let mut lib = env.ctx.library.lock().unwrap();
        lib.publish_subagent("Crew planner", "Plans install crews.", "You plan install crews carefully.", "alice").unwrap();
    }
    let ok = call(args("crew-planner")).unwrap();
    assert!(ok.contains("scout"), "{ok}");
    let item = env.ctx.library.lock().unwrap().get("crew-planner").unwrap();
    assert_eq!((item.kind.as_str(), item.instructions.as_str()), ("subagent", "You plan install crews carefully."));
}

#[test]
fn a_worker_that_finishes_wakes_the_coordinator_with_its_summary() {
    let env = TestEnv::new("worker-report");
    let mock_addr = start_mock_model(vec![r#"{"done":true,"summary":"checked the crews sheet"}"#.to_string()]);
    let mut cfg = env.person_cfg.clone();
    cfg.model_base_url = format!("http://{mock_addr}/v1");
    cfg.model_id = "mock-llm".to_string();
    cfg.api_key = Some("mock-key".to_string());
    let sw_dir = board::person_swarm_dir(&cfg.data_dir, "sw-report").unwrap();
    let handle = scheduler::open_or_create_swarm(&sw_dir, "sw-report", "Report", "alice", None, &cfg, &env.cfg.data_dir, None, Some(env.ctx.clone())).unwrap();
    handle.add_workers("coordinator", "scout", "Check crews", None, None, None, None, None, None, None, None, None).unwrap();
    // Mentions only, and no help from the worker's own post_message: the finish itself must wake the coordinator.
    let got = handle.swarm_wait("coordinator", 0, true, Some(Duration::from_secs(6))).unwrap();
    assert!(!got.timed_out);
    assert!(got.messages.iter().any(|m| m.agent == "scout" && m.text.contains("checked the crews sheet")));
    let _ = handle.kill_swarm();
}
