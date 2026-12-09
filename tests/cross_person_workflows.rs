//! Item 5 Integration Tests: Cross-Person Pipelines (`company/pipelines/` via `agent_handoff`),
//! Shared Pipeline Run History RBAC & Private-Memory Isolation, Company-Wide Same-Job Consolidation,
//! Producer->Consumer Chain Detection, and Unrelated-Job Non-Merge.

use ergon_rs::{
    agent_handoff, library, pipelines, proactive_offers, records, serve_with_gate,
    tool_builder, Config, Person,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    root: PathBuf,
    cfg: Config,
}

impl TestEnv {
    fn new(label: &str, model_base_url: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base.join("test-data").join(format!(
            "cross-person-{}-{}-{label}",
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
            model_base_url: model_base_url.to_string(),
            model_id: "stub-cross".to_string(),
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
        .set_read_timeout(Some(Duration::from_secs(15)))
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

fn person_id_for(addr: SocketAddr, cookie: &str) -> String {
    let me = http_req(addr, "GET", "/api/auth/me", None, Some(cookie));
    assert_eq!(me.status, 200);
    me.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string()
}

struct MockLlm {
    base_url: String,
    stop: Arc<AtomicBool>,
}

impl Drop for MockLlm {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn spawn_mock_llm<F>(handler: F) -> MockLlm
where
    F: Fn(&Value) -> Value + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_c = stop.clone();
    let handler = Arc::new(handler);

    std::thread::spawn(move || {
        while !stop_c.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    loop {
                        match stream.read(&mut chunk) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&chunk[..n]);
                                if let Some(h_end) =
                                    buf.windows(4).position(|w| w == b"\r\n\r\n")
                                {
                                    let head = String::from_utf8_lossy(&buf[..h_end]);
                                    let cl = head
                                        .lines()
                                        .find_map(|l| {
                                            let (k, v) = l.split_once(':')?;
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                v.trim().parse::<usize>().ok()
                                            } else {
                                                None
                                            }
                                        })
                                        .unwrap_or(0);
                                    if buf.len() >= h_end + 4 + cl {
                                        break;
                                    }
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let req_str = String::from_utf8_lossy(&buf);
                    let body_str = req_str.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");
                    let parsed: Value = serde_json::from_str(body_str).unwrap_or_else(|_| json!({}));
                    let resp_val = handler(&parsed);
                    let resp_body = serde_json::to_string(&resp_val).unwrap();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    MockLlm {
        base_url: format!("http://127.0.0.1:{}/v1", addr.port()),
        stop,
    }
}

fn mk_person_cfg(root_cfg: &Config, id: &str, name: &str, role: &str) -> (Person, Config) {
    let p = Person {
        id: id.to_string(),
        name: name.to_string(),
        role: role.to_string(),
    };
    let c = root_cfg.person_config(&p);
    c.ensure_dirs().unwrap();
    (p, c)
}

#[test]
fn cross_person_pipeline_handoff_permissions_approvals_attachments_and_history() {
    let llm = spawn_mock_llm(|req| {
        let msgs = req["messages"].as_array().cloned().unwrap_or_default();
        let all_text = msgs
            .iter()
            .filter_map(|m| m["content"].as_str())
            .collect::<Vec<_>>()
            .join("\n");

        if all_text.contains("STEP1_INTAKE") {
            assert!(
                !all_text.contains("SECRET_FAY_PRIVATE_MEMORY"),
                "Fay's private memory leaked into Ivy's prompt"
            );
            if !all_text.contains("Tool result for write_file") {
                return json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "{\"tool\":\"write_file\",\"args\":{\"path\":\"intake-cedar.txt\",\"content\":\"Client: Cedar\\nItems: 4\\nScope: Roof\\n\"}}"
                        }
                    }]
                });
            }
            return json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"done\":true,\"summary\":\"Created intake-cedar.txt\"}"
                    }
                }]
            });
        }
        if all_text.contains("STEP2_PRICING") {
            assert!(
                !all_text.contains("SECRET_IVY_PRIVATE_MEMORY"),
                "Ivy's private memory leaked into Fay's prompt"
            );
            if !all_text.contains("Tool result for read_file") {
                return json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": "{\"tool\":\"read_file\",\"args\":{\"path\":\"notes/unattached-ivy-secret.txt\"}}"
                        }
                    }]
                });
            }
            assert!(
                !all_text.contains("UNATTACHED_SECRET_DRAFT"),
                "Unattached file content leaked to recipient: {all_text}"
            );
            return json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"done\":true,\"summary\":\"Priced Cedar from attached intake-cedar.txt\"}"
                    }
                }]
            });
        }
        if all_text.contains("STEP4_DISPATCH") {
            assert!(
                !all_text.contains("SECRET_IVY_PRIVATE_MEMORY"),
                "Ivy's private memory leaked into Gus's prompt"
            );
            assert!(
                !all_text.contains("SECRET_FAY_PRIVATE_MEMORY"),
                "Fay's private memory leaked into Gus's prompt"
            );
            return json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"done\":true,\"summary\":\"Dispatched Cedar job after Gus approved.\"}"
                    }
                }]
            });
        }
        json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "{\"done\":true,\"summary\":\"Step completed.\"}"
                }
            }]
        })
    });

    let env = TestEnv::new("cross-pipe", &llm.base_url);
    let addr = spawn_server(env.cfg.clone());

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
    assert_eq!(setup.status, 201, "setup: {}", setup.body);
    let admin_cookie = setup.session_cookie().unwrap();

    for (u, role, name) in [
        ("ivy", "pm", "Ivy Intake"),
        ("fay", "ae", "Fay Pricing"),
        ("gus", "installer", "Gus Dispatch"),
        ("outsider", "member", "Oscar Outsider"),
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

    let ivy_cookie = login(addr, "ivy", "UserPassword!123");
    let fay_cookie = login(addr, "fay", "UserPassword!123");
    let gus_cookie = login(addr, "gus", "UserPassword!123");
    let outsider_cookie = login(addr, "outsider", "UserPassword!123");

    let ivy_pid = person_id_for(addr, &ivy_cookie);
    let fay_pid = person_id_for(addr, &fay_cookie);
    let gus_pid = person_id_for(addr, &gus_cookie);

    // Seed private memories and Ivy's unattached file
    let ivy_cfg = env.cfg.person_config(&Person {
        id: ivy_pid.clone(),
        name: "Ivy".into(),
        role: "pm".into(),
    });
    let fay_cfg = env.cfg.person_config(&Person {
        id: fay_pid.clone(),
        name: "Fay".into(),
        role: "ae".into(),
    });
    let gus_cfg = env.cfg.person_config(&Person {
        id: gus_pid.clone(),
        name: "Gus".into(),
        role: "installer".into(),
    });
    ivy_cfg.ensure_dirs().unwrap();
    fay_cfg.ensure_dirs().unwrap();
    gus_cfg.ensure_dirs().unwrap();
    std::fs::write(
        &ivy_cfg.memory_path,
        "# Memory\n- SECRET_IVY_PRIVATE_MEMORY_DO_NOT_LEAK\n",
    )
    .unwrap();
    std::fs::write(
        &fay_cfg.memory_path,
        "# Memory\n- SECRET_FAY_PRIVATE_MEMORY_DO_NOT_LEAK\n",
    )
    .unwrap();
    std::fs::create_dir_all(ivy_cfg.workspace_dir.join("notes")).unwrap();
    std::fs::write(
        ivy_cfg.workspace_dir.join("notes/unattached-ivy-secret.txt"),
        "UNATTACHED_SECRET_DRAFT\n",
    )
    .unwrap();
    std::fs::write(
        ivy_cfg.workspace_dir.join("request-cedar.txt"),
        "Cedar roof order request",
    )
    .unwrap();

    // Direct check: stage_pipeline_attachments ONLY attaches named refs and rejects memory.md / traversal
    let bogus = agent_handoff::stage_pipeline_attachments(
        &env.cfg.data_dir,
        &ivy_cfg,
        &ivy_pid,
        ergon_rs::auth::Role::Pm,
        &fay_cfg,
        "test-h-bogus",
        &[
            "../memory.md".to_string(),
            "memory.md".to_string(),
            "company:secret".to_string(),
        ],
    );
    assert!(bogus.is_err(), "memory.md / invalid attach ref must fail");

    // 1. Save a company-level cross-person pipeline
    let create_pipe = http_req(
        addr,
        "POST",
        "/api/company/pipelines",
        Some(
            &json!({
                "name": "Intake to Pricing to Dispatch",
                "description": "Cross-person order flow",
                "steps_v2": [
                    {
                        "id": "intake",
                        "label": "Intake",
                        "owner": ivy_pid,
                        "attach": ["request-cedar.txt"],
                        "prompt": "STEP1_INTAKE: create intake-cedar.txt from request-cedar.txt"
                    },
                    {
                        "id": "pricing",
                        "label": "Pricing",
                        "owner": "role:ae",
                        "attach": ["intake-cedar.txt"],
                        "prompt": "STEP2_PRICING: review attached intake-cedar.txt"
                    },
                    {
                        "id": "confirm_dispatch",
                        "label": "Confirm Dispatch",
                        "kind": "checkpoint",
                        "owner": gus_pid,
                        "checkpoint": {
                            "prompt": "Approve dispatch for Cedar?",
                            "input_mode": "choice",
                            "choices": ["Approve", "Reject"]
                        }
                    },
                    {
                        "id": "dispatch",
                        "label": "Dispatch",
                        "owner": gus_pid,
                        "prompt": "STEP4_DISPATCH: finalize dispatch for Cedar"
                    }
                ]
            })
            .to_string(),
        ),
        Some(&ivy_cookie),
    );
    assert_eq!(create_pipe.status, 201, "create company pipeline: {}", create_pipe.body);
    let pid = create_pipe.json()["pipeline"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        env.cfg.data_dir.join("company/pipelines/pipelines.json").exists(),
        "company/pipelines/pipelines.json must be written"
    );

    // Outsider cannot read or run the company pipeline via either endpoint
    let out_get = http_req(
        addr,
        "GET",
        &format!("/api/company/pipelines/{pid}"),
        None,
        Some(&outsider_cookie),
    );
    assert_eq!(out_get.status, 403);
    let out_run_id = http_req(
        addr,
        "POST",
        &format!("/api/company/pipelines/{pid}/run"),
        Some("{}"),
        Some(&outsider_cookie),
    );
    assert_eq!(out_run_id.status, 403);
    let out_run_body = http_req(
        addr,
        "POST",
        "/api/company/pipelines/run",
        Some(&json!({ "pipeline_id": pid }).to_string()),
        Some(&outsider_cookie),
    );
    assert_eq!(
        out_run_body.status,
        403,
        "outsider must get 403 on POST /api/company/pipelines/run with pipeline_id"
    );

    // Step owner Fay CAN list and read it
    let fay_list = http_req(addr, "GET", "/api/company/pipelines", None, Some(&fay_cookie));
    assert_eq!(fay_list.status, 200);
    assert!(fay_list.json()["pipelines"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["id"] == pid));

    // 2. Start the company pipeline run as Ivy
    let start_res = http_req(
        addr,
        "POST",
        &format!("/api/company/pipelines/{pid}/run"),
        Some("{}"),
        Some(&ivy_cookie),
    );
    assert_eq!(start_res.status, 202, "start run: {}", start_res.body);
    let run_id = start_res.json()["run"]["run_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Wait for step 3 (Gus checkpoint) to park
    let mut paused = false;
    for _ in 0..80 {
        let r = http_req(
            addr,
            "GET",
            &format!("/api/company/pipelines/runs/{run_id}"),
            None,
            Some(&gus_cookie),
        );
        assert_eq!(r.status, 200, "gus get run: {}", r.body);
        if r.json()["run"]["status"] == "paused_checkpoint" {
            paused = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(paused, "run never paused at Gus's recipient-side checkpoint");

    // Verify staged attachments in Fay's workspace ONLY include intake-cedar.txt, NOT unattached draft
    let handoffs_raw =
        std::fs::read_to_string(env.cfg.data_dir.join("company/handoffs.json")).unwrap_or_default();
    assert!(
        handoffs_raw.contains("intake-cedar.txt"),
        "expected handoff record with intake-cedar.txt in company/handoffs.json: {handoffs_raw}"
    );
    assert!(
        !fay_cfg.workspace_dir.join("notes/unattached-ivy-secret.txt").exists(),
        "unattached file must never appear in Fay's workspace"
    );

    // Verify recipient-side approval card parked ONLY on Gus's desk (NOT Ivy's or Admin's)
    let gus_decs = records::load_decisions(&gus_cfg.data_dir);
    let cp_dec = gus_decs
        .iter()
        .find(|d| d["kind"] == "checkpoint" && d["pipeline_run_id"] == run_id)
        .expect("checkpoint decision should be parked on Gus's desk");
    let cp_id = cp_dec["id"].as_str().unwrap().to_string();
    assert!(
        !records::load_decisions(&ivy_cfg.data_dir)
            .iter()
            .any(|d| d["id"] == cp_id),
        "checkpoint card must not park on Ivy's desk when owner is Gus"
    );

    // Verify RBAC: Ivy CANNOT approve Gus's checkpoint via company pipeline resume
    let ivy_bad_resume = http_req(
        addr,
        "POST",
        &format!("/api/company/pipelines/runs/{run_id}/resume"),
        Some(&json!({ "action": "approve", "answer": "Approve" }).to_string()),
        Some(&ivy_cookie),
    );
    assert_eq!(
        ivy_bad_resume.status, 403,
        "non-checkpoint-owner Ivy should be forbidden from settling Gus's checkpoint"
    );

    // Approve via Gus's recipient-side decision/resume
    let gus_resume = http_req(
        addr,
        "POST",
        &format!("/api/company/pipelines/runs/{run_id}/resume"),
        Some(&json!({ "action": "approve", "answer": "Approve" }).to_string()),
        Some(&gus_cookie),
    );
    assert!(
        gus_resume.status == 200 || gus_resume.status == 202,
        "gus resume ({}): {}",
        gus_resume.status,
        gus_resume.body
    );

    // Wait for completion
    let mut completed = false;
    let mut final_run = Value::Null;
    for _ in 0..80 {
        let r = http_req(
            addr,
            "GET",
            &format!("/api/company/pipelines/runs/{run_id}"),
            None,
            Some(&fay_cookie),
        );
        assert_eq!(r.status, 200);
        let st = r.json()["run"]["status"].as_str().unwrap_or("").to_string();
        if st == "completed" || st == "failed" || st == "cancelled" {
            final_run = r.json()["run"].clone();
            completed = st == "completed";
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(completed, "company pipeline did not finish ok: {final_run}");

    // 3. Verify run history visibility across all step owners + admin, 403 for outsider, 0 memory leaks
    for (who, cookie) in [
        ("ivy", &ivy_cookie),
        ("fay", &fay_cookie),
        ("gus", &gus_cookie),
        ("admin", &admin_cookie),
    ] {
        let list_r = http_req(addr, "GET", "/api/company/pipelines/runs", None, Some(cookie));
        assert_eq!(list_r.status, 200, "{who} list runs");
        assert!(
            list_r.json()["runs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["run_id"] == run_id),
            "{who} should see {run_id} in run history"
        );
        let det_r = http_req(
            addr,
            "GET",
            &format!("/api/company/pipelines/runs/{run_id}"),
            None,
            Some(cookie),
        );
        assert_eq!(det_r.status, 200, "{who} get run");
        assert!(!det_r.body.contains("SECRET_IVY_PRIVATE_MEMORY"));
        assert!(!det_r.body.contains("SECRET_FAY_PRIVATE_MEMORY"));
    }

    let out_list = http_req(
        addr,
        "GET",
        "/api/company/pipelines/runs",
        None,
        Some(&outsider_cookie),
    );
    assert_eq!(out_list.status, 200);
    assert!(out_list.json()["runs"].as_array().unwrap().is_empty());

    let out_run = http_req(
        addr,
        "GET",
        &format!("/api/company/pipelines/runs/{run_id}"),
        None,
        Some(&outsider_cookie),
    );
    assert_eq!(out_run.status, 403);

    let runs_file =
        std::fs::read_to_string(env.cfg.data_dir.join("company/pipelines/runs.json")).unwrap();
    assert!(!runs_file.contains("SECRET_IVY_PRIVATE_MEMORY"));
    assert!(!runs_file.contains("SECRET_FAY_PRIVATE_MEMORY"));
}

#[test]
fn company_wide_same_job_consolidation_and_unrelated_non_merge() {
    let llm = spawn_mock_llm(|req| {
        let prompt = req["messages"]
            .as_array()
            .and_then(|arr| arr.last())
            .and_then(|m| m["content"].as_str())
            .unwrap_or("");
        if prompt.contains("branch-sales-tax") || prompt.to_lowercase().contains("tax") {
            return json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"same_job\": true, \"key\": \"branch-sales-tax\", \"tool_name\": \"Branch Sales Tax Totaller\", \"tool_description\": \"Compute branch sales tax totals from sales CSV at the configured tax rate.\", \"params\": [\"file\", \"rate\", \"out_file\"], \"diff_summary\": \"Each branch uses a different sales tax rate\"}"
                    }
                }]
            });
        }
        json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "{\"same_job\": false, \"reason\": \"different job types\"}"
                }
            }]
        })
    });

    let env = TestEnv::new("same-job", &llm.base_url);
    let (alex, alex_cfg) = mk_person_cfg(&env.cfg, "alex", "Alex", "member");
    let (blair, blair_cfg) = mk_person_cfg(&env.cfg, "blair", "Blair", "member");
    let (casey, casey_cfg) = mk_person_cfg(&env.cfg, "casey", "Casey", "member");
    let (paul, paul_cfg) = mk_person_cfg(&env.cfg, "paul", "Paul", "member");
    let (quinn, quinn_cfg) = mk_person_cfg(&env.cfg, "quinn", "Quinn", "member");

    let csv_body = "item,amount\nWidget,100\nGadget,200\n";
    let seed_tax = |cfg: &Config, pid: &str, rate: &str, f1: &str, f2: &str, o1: &str, o2: &str| {
        std::fs::write(cfg.workspace_dir.join(f1), csv_body).unwrap();
        std::fs::write(cfg.workspace_dir.join(f2), csv_body).unwrap();
        std::fs::write(cfg.workspace_dir.join(o1), "{\"total\":300}\n").unwrap();
        std::fs::write(cfg.workspace_dir.join(o2), "{\"total\":300}\n").unwrap();
        let entries = vec![
            json!({
                "ts_ms": 1_700_000_001_000u64,
                "person_id": pid,
                "task": format!("Calculate branch sales tax at {rate} from {f1} and write JSON summary to {o1}"),
                "summary": format!("Read {f1}, applied {rate} tax rate, wrote {o1}"),
                "files": [o1],
                "finished": true,
                "ms": 12000
            }),
            json!({
                "ts_ms": 1_700_000_002_000u64,
                "person_id": pid,
                "task": format!("Calculate branch sales tax at {rate} from {f2} and write JSON summary to {o2}"),
                "summary": format!("Read {f2}, applied {rate} tax rate, wrote {o2}"),
                "files": [o2],
                "finished": true,
                "ms": 11000
            }),
        ];
        std::fs::write(
            records::work_path(&cfg.data_dir),
            json!({ "entries": entries }).to_string(),
        )
        .unwrap();
    };
    seed_tax(&alex_cfg, "alex", "5%", "north-q1.csv", "north-q2.csv", "north-q1.json", "north-q2.json");
    seed_tax(&blair_cfg, "blair", "8%", "south-q1.csv", "south-q2.csv", "south-q1.json", "south-q2.json");
    seed_tax(&casey_cfg, "casey", "6%", "east-q1.csv", "east-q2.csv", "east-q1.json", "east-q2.json");

    // Control unrelated jobs sharing keywords ("weekly harbor order")
    std::fs::write(paul_cfg.workspace_dir.join("order-rows-a.csv"), "sku,qty\nA,2\n").unwrap();
    std::fs::write(paul_cfg.workspace_dir.join("order-rows-b.csv"), "sku,qty\nB,4\n").unwrap();
    std::fs::write(paul_cfg.workspace_dir.join("row-count-a.txt"), "1 rows\n").unwrap();
    std::fs::write(paul_cfg.workspace_dir.join("row-count-b.txt"), "1 rows\n").unwrap();
    std::fs::write(
        records::work_path(&paul_cfg.data_dir),
        json!({
            "entries": [
                {
                    "ts_ms": 1_700_000_010_000u64,
                    "person_id": "paul",
                    "task": "Count CSV order rows in order-rows-a.csv for the weekly harbor order and save count to row-count-a.txt",
                    "summary": "Counted rows in order-rows-a.csv, wrote row-count-a.txt",
                    "files": ["row-count-a.txt"],
                    "finished": true
                },
                {
                    "ts_ms": 1_700_000_011_000u64,
                    "person_id": "paul",
                    "task": "Count CSV order rows in order-rows-b.csv for the weekly harbor order and save count to row-count-b.txt",
                    "summary": "Counted rows in order-rows-b.csv, wrote row-count-b.txt",
                    "files": ["row-count-b.txt"],
                    "finished": true
                }
            ]
        })
        .to_string(),
    )
    .unwrap();

    std::fs::write(quinn_cfg.workspace_dir.join("status-notes-a.md"), "# Status\nOK\n").unwrap();
    std::fs::write(quinn_cfg.workspace_dir.join("status-notes-b.md"), "# Status\nOK\n").unwrap();
    std::fs::write(quinn_cfg.workspace_dir.join("exec-memo-a.txt"), "Memo A\n").unwrap();
    std::fs::write(quinn_cfg.workspace_dir.join("exec-memo-b.txt"), "Memo B\n").unwrap();
    std::fs::write(
        records::work_path(&quinn_cfg.data_dir),
        json!({
            "entries": [
                {
                    "ts_ms": 1_700_000_020_000u64,
                    "person_id": "quinn",
                    "task": "Draft executive status memo from status-notes-a.md for the weekly harbor order and save to exec-memo-a.txt",
                    "summary": "Read status-notes-a.md, drafted exec-memo-a.txt",
                    "files": ["exec-memo-a.txt"],
                    "finished": true
                },
                {
                    "ts_ms": 1_700_000_021_000u64,
                    "person_id": "quinn",
                    "task": "Draft executive status memo from status-notes-b.md for the weekly harbor order and save to exec-memo-b.txt",
                    "summary": "Read status-notes-b.md, drafted exec-memo-b.txt",
                    "files": ["exec-memo-b.txt"],
                    "finished": true
                }
            ]
        })
        .to_string(),
    )
    .unwrap();

    let people = vec![
        (alex, alex_cfg.clone()),
        (blair, blair_cfg.clone()),
        (casey, casey_cfg.clone()),
        (paul, paul_cfg.clone()),
        (quinn, quinn_cfg.clone()),
    ];

    let chains = proactive_offers::detect_chain_candidates(&people);
    assert!(chains.is_empty(), "unrelated jobs / tax jobs must not trigger fake chain");

    let groups = proactive_offers::detect_same_job_groups(&people, &HashMap::new());
    assert_eq!(groups.len(), 1, "expected exactly 1 same-job group, got: {groups:?}");
    let owner_ids: Vec<&str> = groups[0].owners.iter().map(|(id, _)| id.as_str()).collect();
    assert!(owner_ids.contains(&"alex") && owner_ids.contains(&"blair") && owner_ids.contains(&"casey"));
    assert!(!owner_ids.contains(&"paul") && !owner_ids.contains(&"quinn"), "control employees must NOT merge");

    let mut lib = library::Library::default();
    let company = proactive_offers::analyze_company_offers(&env.cfg, &people, &lib, None);
    assert_eq!(company.shared_plans.len(), 1, "must propose ONE shared build plan");
    assert!(
        !company.covered_people.contains("paul") && !company.covered_people.contains("quinn"),
        "control people must not be covered by shared plan"
    );

    // Stage ONE shared parameterized ToolPackage and park coordinated tool_offer across alex, blair, casey
    let mut setup = BTreeMap::new();
    setup.insert("sample.csv".to_string(), csv_body.to_string());
    let script = r#"pub fn main(file, rate, out_file) {
    let rows = host_parse_csv(host_query_table(`{"path": "${file}", "limit": 1000}`));
    let sub = 0.0;
    for r in rows {
        if r[0].starts_with("error") { return r[0]; }
        if r[0] == "item" || r.len() < 2 { continue; }
        sub += r[1].trim().parse::<f64>().unwrap_or(0.0);
    }
    let clean_rate = rate.replace("%", "").trim().parse::<f64>().unwrap_or(0.0) / 100.0;
    let tax = sub * clean_rate;
    let body = `{"subtotal": ${sub}, "tax": ${tax}}`;
    host_workspace_write(out_file, body);
    `tax=${tax}`
}"#;
    let mut expect_files = BTreeMap::new();
    expect_files.insert("out.json".to_string(), "15.0".to_string());
    let shared_owners = vec![
        ("alex".to_string(), alex_cfg.data_dir.clone()),
        ("blair".to_string(), blair_cfg.data_dir.clone()),
        ("casey".to_string(), casey_cfg.data_dir.clone()),
    ];
    let pkg = tool_builder::unasked_shared(
        vec!["north-q1.json".to_string()],
        shared_owners,
        || {
            tool_builder::stage_tool_for_approval(
                &env.cfg.data_dir,
                &alex_cfg,
                "alex",
                "",
                "Branch Sales Tax Totaller",
                "Summarize sales tax by branch rate.",
                vec!["file".into(), "rate".into(), "out_file".into()],
                script.to_string(),
                vec![tool_builder::ToolTestCase {
                    name: "rate-5pct".into(),
                    setup_files: setup,
                    args: vec!["sample.csv".into(), "5%".into(), "out.json".into()],
                    expect_ok: true,
                    expect_output_contains: Some("tax=15.0".into()),
                    expect_files,
                }],
            )
        },
    )
    .expect("shared tool package should stage and park");
    assert_eq!(pkg.status, "pending_approval");
    assert_eq!(pkg.shared_owners, vec!["alex", "blair", "casey"]);

    // Every shared owner received the SAME coordinated offer pointing to ONE tool_package_id
    let a_decs = records::load_decisions(&alex_cfg.data_dir);
    let b_decs = records::load_decisions(&blair_cfg.data_dir);
    let c_decs = records::load_decisions(&casey_cfg.data_dir);
    assert_eq!(a_decs.iter().filter(|d| d["kind"] == "tool_offer").count(), 1);
    assert_eq!(b_decs.iter().filter(|d| d["kind"] == "tool_offer").count(), 1);
    assert_eq!(c_decs.iter().filter(|d| d["kind"] == "tool_offer").count(), 1);
    assert_eq!(a_decs[0]["tool_package_id"], b_decs[0]["tool_package_id"]);
    assert_eq!(b_decs[0]["tool_package_id"], c_decs[0]["tool_package_id"]);

    // When Alex approves and then Blair approves, ONLY 1 shared item enters the library!
    let msg_a = tool_builder::settle_tool_offer_decision(
        &env.cfg.data_dir,
        &alex_cfg.data_dir,
        &mut lib,
        &a_decs[0],
        true,
    );
    assert!(msg_a.contains("Approved"), "{msg_a}");
    let msg_b = tool_builder::settle_tool_offer_decision(
        &env.cfg.data_dir,
        &blair_cfg.data_dir,
        &mut lib,
        &b_decs[0],
        true,
    );
    assert!(msg_b.contains("Approved"), "{msg_b}");
    assert_eq!(
        lib.items.len(),
        1,
        "shared consolidation must produce ONE library tool, not multiple: {:?}",
        lib.items.iter().map(|i| &i.id).collect::<Vec<_>>()
    );
    assert!(library::load_suite(&alex_cfg.data_dir).installed.contains(&lib.items[0].id));
    assert!(library::load_suite(&blair_cfg.data_dir).installed.contains(&lib.items[0].id));
}

#[test]
fn producer_consumer_chain_detection_and_one_coordinated_card() {
    let llm = spawn_mock_llm(|_| {
        json!({
            "choices": [{
                "message": {
                    "role": "assistant",
                    "content": "{\"same_job\": false}"
                }
            }]
        })
    });
    let env = TestEnv::new("chain", &llm.base_url);
    let (ivy, ivy_cfg) = mk_person_cfg(&env.cfg, "ivy", "Ivy", "pm");
    let (fay, fay_cfg) = mk_person_cfg(&env.cfg, "fay", "Fay", "ae");
    let (gus, gus_cfg) = mk_person_cfg(&env.cfg, "gus", "Gus", "installer");

    let mut ivy_entries = Vec::new();
    let mut fay_entries = Vec::new();
    let mut gus_entries = Vec::new();
    for (idx, (client, date, t0)) in [
        ("harbor", "2026-12-01", 1_700_100_000_000u64),
        ("beacon", "2026-12-02", 1_700_200_000_000u64),
    ]
    .into_iter()
    .enumerate()
    {
        let req_f = format!("request-{client}-{date}.txt");
        let intake_f = format!("intake-{client}-{date}.txt");
        let quote_f = format!("quote-{client}-{date}.txt");
        let disp_f = format!("dispatch-{client}-{date}.txt");

        std::fs::write(ivy_cfg.workspace_dir.join(&req_f), format!("req {client} {idx}")).unwrap();
        std::fs::write(ivy_cfg.workspace_dir.join(&intake_f), format!("intake {client}")).unwrap();
        std::fs::write(fay_cfg.workspace_dir.join(&intake_f), format!("intake {client}")).unwrap();
        std::fs::write(fay_cfg.workspace_dir.join(&quote_f), format!("quote {client}")).unwrap();
        std::fs::write(gus_cfg.workspace_dir.join(&quote_f), format!("quote {client}")).unwrap();
        std::fs::write(gus_cfg.workspace_dir.join(&disp_f), format!("dispatch {client}")).unwrap();

        ivy_entries.push(json!({
            "ts_ms": t0,
            "person_id": "ivy",
            "task": format!("Intake request file {req_f} for client {client} dated {date} and write normalized brief to {intake_f}"),
            "summary": format!("Read {req_f}, wrote {intake_f}"),
            "files": [intake_f],
            "finished": true
        }));
        fay_entries.push(json!({
            "ts_ms": t0 + 120_000,
            "person_id": "fay",
            "task": format!("Price order from {intake_f} for client {client} dated {date} and write itemized quote to {quote_f}"),
            "summary": format!("Read {intake_f}, wrote {quote_f}"),
            "files": [quote_f],
            "finished": true
        }));
        gus_entries.push(json!({
            "ts_ms": t0 + 240_000,
            "person_id": "gus",
            "task": format!("Schedule dispatch from {quote_f} for client {client} dated {date} and write dispatch sheet to {disp_f}"),
            "summary": format!("Read {quote_f}, wrote {disp_f}"),
            "files": [disp_f],
            "finished": true
        }));
    }

    std::fs::write(
        records::work_path(&ivy_cfg.data_dir),
        json!({ "entries": ivy_entries }).to_string(),
    )
    .unwrap();
    std::fs::write(
        records::work_path(&fay_cfg.data_dir),
        json!({ "entries": fay_entries }).to_string(),
    )
    .unwrap();
    std::fs::write(
        records::work_path(&gus_cfg.data_dir),
        json!({ "entries": gus_entries }).to_string(),
    )
    .unwrap();

    let people = vec![
        (ivy, ivy_cfg.clone()),
        (fay, fay_cfg.clone()),
        (gus, gus_cfg.clone()),
    ];
    let lib = library::Library::default();
    let company = proactive_offers::analyze_company_offers(&env.cfg, &people, &lib, None);

    assert_eq!(
        company.chain_cards.len(),
        1,
        "must propose ONE coordinated chain card across owners, got: {:?}",
        company.chain_cards
    );
    assert!(
        company.shared_plans.is_empty(),
        "chain steps with distinct roles/jobs must not be conflated with same-job tools"
    );

    let ivy_decs = records::load_decisions(&ivy_cfg.data_dir);
    let fay_decs = records::load_decisions(&fay_cfg.data_dir);
    let gus_decs = records::load_decisions(&gus_cfg.data_dir);
    let ivy_chain = ivy_decs.iter().find(|d| d["kind"] == "chain_offer").unwrap();
    let fay_chain = fay_decs.iter().find(|d| d["kind"] == "chain_offer").unwrap();
    let gus_chain = gus_decs.iter().find(|d| d["kind"] == "chain_offer").unwrap();
    assert_eq!(ivy_chain["coordinated_group_id"], fay_chain["coordinated_group_id"]);
    assert_eq!(fay_chain["coordinated_group_id"], gus_chain["coordinated_group_id"]);

    // Approving by Ivy creates ONE company pipeline in company/pipelines/pipelines.json
    let settle_msg = proactive_offers::settle_chain_offer_decision(
        &env.cfg.data_dir,
        "ivy",
        ivy_chain,
        true,
    );
    assert!(settle_msg.contains("Approved"), "{settle_msg}");
    let cps = pipelines::load_company_pipelines(&env.cfg.data_dir);
    assert_eq!(cps.len(), 1);
    assert_eq!(cps[0].steps.len(), 3);
    assert_eq!(cps[0].owners, vec!["ivy", "fay", "gus"]);
    assert_eq!(cps[0].steps[0].owner().as_deref(), Some("ivy"));
    assert_eq!(cps[0].steps[1].owner().as_deref(), Some("fay"));
    assert_eq!(cps[0].steps[2].owner().as_deref(), Some("gus"));
}
