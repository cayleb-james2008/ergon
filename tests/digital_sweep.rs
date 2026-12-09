//! Item 2 Integration Tests: Chat import (Slack/Teams), shared-drive systems scan,
//! OCR/told paper & phone workflows, first-sign-in employee interview, and Digital Score.

use ergon_rs::auth::Role;
use ergon_rs::{
    company_map, desktop_control, execute_tool_full, import, import_chat, library,
    pc_inventory, readiness, serve_with_gate, Config, Person, ToolCtx,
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
            "digital-sweep-{}-{}-{label}",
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

fn setup_admin_and_member(addr: SocketAddr) -> (String, String, String) {
    let setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(
            &json!({
                "username": "admin",
                "password": "AdminPassword!123",
                "display_name": "Ana Brandt",
                "email": "ana@harbor.example"
            })
            .to_string(),
        ),
        None,
    );
    assert_eq!(setup.status, 201, "{}", setup.body);
    let admin_cookie = setup.session_cookie().unwrap();

    let create_vik = http_req(
        addr,
        "POST",
        "/api/auth/users",
        Some(
            &json!({
                "username": "vik",
                "password": "UserPassword!123",
                "role": "member",
                "display_name": "Vik Cole",
                "email": "vik@harbor.example"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
    );
    assert_eq!(create_vik.status, 201, "{}", create_vik.body);
    let vik_pid = create_vik.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string();

    let login_vik = http_req(
        addr,
        "POST",
        "/api/auth/login",
        Some(&json!({ "username": "vik", "password": "UserPassword!123" }).to_string()),
        None,
    );
    assert_eq!(login_vik.status, 200);
    let vik_cookie = login_vik.session_cookie().unwrap();
    (admin_cookie, vik_cookie, vik_pid)
}

#[test]
fn slack_and_teams_chat_import_and_shared_drive_feed_company_map() {
    let env = TestEnv::new("chat-shared");

    // 1. Import Slack JSON export into source="chat"
    let slack_path = env.cfg.workspace_dir.join("slack.json");
    std::fs::write(
        &slack_path,
        r#"{
            "channel": "lab-cases",
            "users": [
                {"id": "U1", "real_name": "Vik Cole", "email": "vik@harbor.example"},
                {"id": "U2", "real_name": "Ana Brandt", "email": "ana@harbor.example"}
            ],
            "messages": [
                {"type": "message", "user": "U1", "ts": "1731315600.000100", "text": "Crown Lab Dispatch: printed Dentrix lab slip for <@U2>."},
                {"type": "message", "user": "U2", "ts": "1731488400.000100", "text": "Crown Lab Dispatch: logged tracking in QuickBooks."}
            ]
        }"#,
    )
    .unwrap();
    let res = import::import_records(
        &env.cfg,
        &env.cfg.data_dir,
        Role::Admin,
        "default",
        &json!({ "source": "chat", "file": "slack.json" }),
    )
    .unwrap();
    assert!(res.contains("\"rows\":2"), "{res}");

    // Also verify Teams JSON & CSV parsers directly.
    let teams_csv = env.cfg.workspace_dir.join("teams.csv");
    std::fs::write(
        &teams_csv,
        "Timestamp,Sender,Email,Channel,Message\n2026-11-11T09:00:00Z,Sam Ortiz,sam@harbor.example,Intake,\"Referral triage entered in WebPT\"\n",
    )
    .unwrap();
    let tbl = import_chat::open_chat(&teams_csv).unwrap();
    assert_eq!(tbl.rows.count(), 1);

    // 2. Shared-drive scan -> company/shared_systems.json + company_map evidence
    let shared_dir = env.root.join("shared-drive");
    std::fs::create_dir_all(shared_dir.join("Ops")).unwrap();
    std::fs::write(
        shared_dir.join("Ops/Patient_Waitlist_Master.csv"),
        "Patient,Phone,Status,Owner\nAlice,555-0101,Waiting,Vik Cole\nBob,555-0102,Booked,Ana Brandt\n",
    )
    .unwrap();
    let scanned = pc_inventory::scan_shared_dir(&shared_dir);
    assert_eq!(scanned.len(), 1, "{scanned:?}");
    assert_eq!(scanned[0]["name"], "Patient Waitlist Master");
    assert_eq!(scanned[0]["owners"], json!(["Vik Cole", "Ana Brandt"]));
    assert!(scanned[0]["row_hint"].as_str().unwrap().contains("2 rows"));

    let tok = desktop_control::mint_pair_token(&env.cfg.data_dir, "default", "default", "FRONT-PC", None).unwrap();
    let node = desktop_control::pair_node_with_token(
        &env.cfg.data_dir,
        tok["token"].as_str().unwrap(),
        "FRONT-PC",
        "linux",
        "x86_64",
        Some("sim"),
    )
    .unwrap();
    pc_inventory::on_report(
        &env.cfg.data_dir,
        &node,
        &json!({ "host": "FRONT-PC", "shared_systems": scanned }),
    );
    let stored_systems = pc_inventory::load_shared_systems(&env.cfg.data_dir);
    assert_eq!(stored_systems.len(), 1);
    assert_eq!(stored_systems[0]["name"], "Patient Waitlist Master");
    assert!(pc_inventory::shared_systems_path(&env.cfg.data_dir).is_file());

    // 3. company_map::gather includes both chat (ch*) and shared_systems (s*) evidence
    let ev = company_map::gather(&env.cfg, &env.cfg.data_dir, None);
    assert_eq!(ev.domain, "harbor.example");
    assert!(ev.text.contains("CHAT MESSAGES"), "{}", ev.text);
    assert!(ev.text.contains("ch1"), "{}", ev.text);
    assert!(ev.text.contains("SHARED DRIVE SYSTEMS OF RECORD"), "{}", ev.text);
    assert!(ev.text.contains("s1: \"Patient Waitlist Master\""), "{}", ev.text);

    // 4. company_map::verify keeps chat-only workflow citing ch1 + s1
    let draft = json!({
        "people": [
            {"name": "Vik Cole", "email": "vik@harbor.example", "role": "Front desk", "evidence": ["ch1"]},
            {"name": "Ana Brandt", "email": "ana@harbor.example", "role": "Office manager", "evidence": ["ch2"]}
        ],
        "tools": [
            {"name": "Dentrix", "evidence": ["ch1"]},
            {"name": "QuickBooks", "evidence": ["ch2"]},
            {"name": "Patient Waitlist Master", "evidence": ["s1"]}
        ],
        "workflows": [
            {
                "name": "Crown Lab Dispatch",
                "cadence": "week",
                "steps": [
                    {"order": 1, "owner": "Vik Cole", "tool_or_app": "Dentrix", "action": "Print lab slip", "evidence": ["ch1"]},
                    {"order": 2, "owner": "Ana Brandt", "tool_or_app": "QuickBooks", "action": "Log tracking", "evidence": ["ch2"]}
                ],
                "handoffs": [{"to": "Ana Brandt", "condition": "lab slip printed", "evidence": ["ch1"]}]
            }
        ]
    });
    let verified = company_map::verify(&draft, &ev);
    assert_eq!(verified["workflows"].as_array().unwrap().len(), 1);
    assert_eq!(verified["workflows"][0]["steps"][0]["evidence"], json!(["ch1"]));
}

#[test]
fn ocr_paper_phone_told_and_first_signin_interview_and_digital_score() {
    let env = TestEnv::new("score-e2e");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, vik_cookie, vik_pid) = setup_admin_and_member(addr);

    // Seed old team_agents + signal_rules files to prove Digital Score ignores them completely.
    std::fs::create_dir_all(env.cfg.data_dir.join("company")).unwrap();
    std::fs::write(
        env.cfg.data_dir.join("company/team_agents.json"),
        r#"{"agents":[{"id":"ta1","name":"Ghost Agent","human_owner_id":"default","human_owner_name":"Ana","archetype":"expert","scope":"company","access_tier":"shared_knowledge","donts_policy":[],"created_ms":1,"updated_ms":1}]}"#,
    )
    .unwrap();
    std::fs::write(
        env.cfg.data_dir.join("company/signal_rules.json"),
        r#"{"rules":[{"id":"sr1","name":"Ghost Rule","event_kind":"invoice_received","prompt_template":"do thing","enabled":true,"created_ms":1,"updated_ms":1}]}"#,
    )
    .unwrap();

    // Empty workflows => Digital Score must be 0 even with team_agents & signal_rules present!
    let r0 = http_req(addr, "GET", "/api/management/readiness", None, Some(&admin_cookie));
    assert_eq!(r0.status, 200);
    let j0 = r0.json();
    assert_eq!(j0["digital_score"], 0);
    assert_eq!(j0["overall_score"], 0);
    assert!(j0["counts"].get("team_agents").is_none());
    assert!(j0["counts"].get("signal_rules").is_none());

    let r0_ent = http_req(addr, "GET", "/api/enterprise/readiness", None, Some(&admin_cookie));
    assert_eq!(r0_ent.status, 200);
    assert_eq!(r0_ent.json()["digital_score"], 0);

    // (c) Paper/scan photo drop via OCR + intake API -> source="told", state="manual"
    let vik_cfg = env.cfg.person_config(&Person {
        id: vik_pid.clone(),
        name: "Vik Cole".into(),
        role: "member".into(),
    });
    vik_cfg.ensure_dirs().unwrap();
    let scan_src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/scanned-invoice.jpg");
    std::fs::copy(&scan_src, vik_cfg.workspace_dir.join("paper-invoice.jpg")).unwrap();

    let r_intake = http_req(
        addr,
        "POST",
        "/api/company/workflows/intake",
        Some(
            &json!({
                "file": "paper-invoice.jpg",
                "name": "Paper Supplier Invoice Entry",
                "cadence": "week",
                "minutes_per_run": 30
            })
            .to_string(),
        ),
        Some(&vik_cookie),
    );
    assert_eq!(r_intake.status, 201, "{}", r_intake.body);
    assert_eq!(r_intake.json()["workflow"]["source"], "told");
    assert_eq!(r_intake.json()["workflow"]["state"], "manual");

    // Also phone-told step via `workflow` tool action="tell" for member Vik
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let vik_ctx = ToolCtx {
        library: lib,
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: vik_pid.clone(),
    };
    let told_out = execute_tool_full(
        &vik_cfg,
        &vik_ctx,
        "workflow",
        &json!({
            "action": "tell",
            "name": "Morning Lab Phone Check",
            "cadence": "day",
            "minutes_per_run": 10,
            "steps": [{"order": 1, "owner": "Vik Cole", "tool_or_app": "Phone", "action": "Call lab for case ETA"}]
        }),
    )
    .unwrap();
    let told_wf: Value = serde_json::from_str(&told_out).unwrap();
    assert_eq!(told_wf["workflow"]["source"], "told");
    assert_eq!(told_wf["workflow"]["state"], "manual");

    // (d) First-sign-in employee interview via bootstrap + HTTP GET/POST
    let boot = http_req(addr, "GET", "/api/session/bootstrap", None, Some(&vik_cookie)).json();
    assert_eq!(boot["onboarding_interview"]["needed"], true);
    let iv_get = http_req(addr, "GET", "/api/onboarding/interview", None, Some(&vik_cookie)).json();
    assert_eq!(iv_get["needed"], true);
    assert_eq!(iv_get["questions"].as_array().unwrap().len(), 3);

    let iv_post = http_req(
        addr,
        "POST",
        "/api/onboarding/interview",
        Some(
            &json!({
                "answers": {
                    "daily_work": "Confirm tomorrow patient slots in Dentrix (20 min)",
                    "waits_on": "Ana Brandt for schedule overrides",
                    "paper_or_phone": "Write walk-in messages on reception pad",
                    "cadence": "day",
                    "minutes_per_run": 20
                }
            })
            .to_string(),
        ),
        Some(&vik_cookie),
    );
    assert_eq!(iv_post.status, 200, "{}", iv_post.body);
    assert!(iv_post.json()["count"].as_u64().unwrap() >= 1);
    let iv_after = http_req(addr, "GET", "/api/onboarding/interview", None, Some(&vik_cookie)).json();
    assert_eq!(iv_after["needed"], false);

    // Add 1 automated (100 min/wk) and 1 assisted (50 min/wk) workflow for Ana Brandt (office)
    let r_auto = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(
            &json!({
                "name": "Automated Claims Export",
                "cadence": "day",
                "minutes_per_run": 20,
                "state": "automated",
                "library_tool_id": "claims-exporter",
                "source": "taught",
                "steps": [{"order": 1, "owner": "Ana Brandt", "tool_or_app": "claims-exporter", "action": "Export claims"}]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
    );
    assert_eq!(r_auto.status, 201, "{}", r_auto.body);

    let r_asst = http_req(
        addr,
        "POST",
        "/api/company/workflows",
        Some(
            &json!({
                "name": "Assisted Waitlist Texts",
                "cadence": "week",
                "minutes_per_run": 50,
                "state": "assisted",
                "source": "taught",
                "steps": [{"order": 1, "owner": "Ana Brandt", "tool_or_app": "Dentrix", "action": "Draft texts"}]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
    );
    assert_eq!(r_asst.status, 201, "{}", r_asst.body);

    // Verify Digital Score math strictly from company/workflows.json:
    // Manual: Paper Supplier Invoice Entry (30*1=30) + Morning Lab Phone Check (10*5=50) + daily_work (20*5=100) + paper_or_phone (0) = 4 workflows, 180 min/wk
    // Assisted: Assisted Waitlist Texts (50*1=50) = 1 workflow, 50 min/wk
    // Automated: Automated Claims Export (20*5=100) = 1 workflow, 100 min/wk
    // Total = 6 workflows, 330 min/wk
    // Score by minutes = round((100*100 + 50*50) / 330) = round(12500 / 330) = 38
    let r1 = http_req(addr, "GET", "/api/management/readiness", None, Some(&admin_cookie));
    assert_eq!(r1.status, 200);
    let score = r1.json();
    assert_eq!(score["workflows"]["total"], 6, "{score}");
    assert_eq!(score["workflows"]["manual"], 4, "{score}");
    assert_eq!(score["workflows"]["assisted"], 1, "{score}");
    assert_eq!(score["workflows"]["automated"], 1, "{score}");
    assert_eq!(score["minutes_per_week"]["total"], 330.0, "{score}");
    assert_eq!(score["minutes_per_week"]["automated"], 100.0, "{score}");
    assert_eq!(score["minutes_per_week"]["assisted"], 50.0, "{score}");
    assert_eq!(score["minutes_per_week"]["manual"], 180.0, "{score}");
    assert_eq!(score["digital_score"], 38, "{score}");
    assert!(score["summary_line"].as_str().unwrap().starts_with("Digital score: 38%"));
    assert!(score["by_role"].as_array().unwrap().len() >= 2, "{score}");
    assert!(score["by_person"].as_array().unwrap().len() >= 2, "{score}");
    assert!(score.get("team_agents").is_none() && score["counts"].get("team_agents").is_none());
    assert!(score.get("signal_rules").is_none() && score["counts"].get("signal_rules").is_none());

    // Ensure readiness::compute_readiness_scorecard directly matches HTTP output
    let direct = readiness::compute_readiness_scorecard(&env.cfg.data_dir, &[]);
    assert_eq!(direct["workflows"], score["workflows"]);
    assert_eq!(direct["minutes_per_week"], score["minutes_per_week"]);
}
