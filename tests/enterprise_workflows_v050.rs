//! Wave 2 Enterprise Workflows Integration Tests (`enterprise_workflows_v050.rs`):
//! 1. Multi-model tiered router, data sovereignty (`zero_retention`, `local_only`),
//!    and cost-per-accepted-deliverable economics (`/api/economics/summary`, `/api/management/economics`, `/api/management/routing-policy`).
//! 2. Fast calibrated triage classifier (`/api/triage/classify`, `/api/triage/prioritize`).
//! 3. Verifiable Goal Loops with finish criteria and budget caps (`/api/goals*`).
//! 4. Workflow Delegation Audit + 1-click conversion (`/api/delegation/audit*`).
//! 5. Multiplayer Team Agents, `donts_policy`, Peer-Cannot-Grant-Privilege (`403` + tripwire),
//!    Decision Precedents folded into `decisions.md` + `brief.md`, and Signal Triggers.
//! 6. CSP-hardened interactive artifacts + `.md` twin, annotations, and shared proposals.
//! 7. Blind private evals, Team Champions, 6-Dimension Readiness, artifact-class quality rules,
//!    and playbook `build_pattern` + `lifecycle_stage`.

use ergon_rs::{
    context_synthesis, model_router, playbooks, quality_bar, serve_with_gate, team_agents,
    token_economy, tripwire, Config,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempEnv {
    root: PathBuf,
    cfg: Config,
}

impl TempEnv {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base
            .join("test-data")
            .join(format!("ent-v050-{}-{}-{label}", std::process::id(), id));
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

impl Drop for TempEnv {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct HttpRes {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

impl HttpRes {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }

    fn session_cookie(&self) -> Option<String> {
        self.headers
            .get("set-cookie")
            .and_then(|v| v.split(';').next())
            .map(str::to_string)
    }
}

fn spawn_test_http(cfg: Config) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, cfg, None);
    });
    for _ in 0..40 {
        if TcpStream::connect(addr).is_ok() {
            return addr;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    addr
}

fn http_req(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    cookie: Option<&str>,
    extra_headers: &[(&str, &str)],
) -> HttpRes {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let body_bytes = body.map(|s| s.as_bytes()).unwrap_or(&[]);
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body_bytes.len()
    );
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    for (k, v) in extra_headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(body_bytes).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head_str = String::from_utf8_lossy(&raw[..split]);
    let mut lines = head_str.lines();
    let status = lines
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("500")
        .parse::<u16>()
        .unwrap();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }
    HttpRes {
        status,
        headers,
        body: String::from_utf8_lossy(&raw[split + 4..]).to_string(),
    }
}

#[test]
fn economics_router_triage_goals_and_delegation_http_flow() {
    let env = TempEnv::new("econ-goals");
    let addr = spawn_test_http(env.cfg.clone());

    let r_setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(r#"{"username":"admin","password":"password-1234","display_name":"Admin"}"#),
        None,
        &[],
    );
    assert_eq!(r_setup.status, 201, "{}", r_setup.body);
    let admin_cookie = r_setup.session_cookie().unwrap();
    let admin_pid = r_setup.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string();
    let admin_dir = env.cfg.data_dir.join("people").join(&admin_pid);

    // 1. Economics & Routing Policy
    token_economy::record_deliverable_economics(&admin_dir, "fast", 0.02, true, false).unwrap();
    token_economy::record_deliverable_economics(&admin_dir, "deep", 0.18, true, true).unwrap();

    let r_pol = http_req(
        addr,
        "POST",
        "/api/management/routing-policy",
        Some(&json!({ "sovereignty_mode": "zero_retention", "daily_budget_usd": 15.0 }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_pol.status, 200, "{}", r_pol.body);
    assert_eq!(r_pol.json()["policy"]["sovereignty_policy"], "zero_retention");

    let route = model_router::select_model_route(
        &env.cfg.data_dir,
        "coding",
        Some("https://api.example.com/v1"),
    );
    assert_eq!(route.tier, "deep");
    // Choosing the mode alone is a label; it counts once an admin confirms the provider's own setting.
    assert!(!route.zdr_enforced);
    ergon_rs::watch::confirm_provider_no_training(&env.cfg.data_dir, "https://api.example.com/v1", "Admin", ergon_rs::watch::now()).unwrap();
    let route = model_router::select_model_route(&env.cfg.data_dir, "coding", Some("https://api.example.com/v1"));
    assert!(route.zdr_enforced);

    let r_econ = http_req(
        addr,
        "GET",
        "/api/management/economics",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_econ.status, 200, "{}", r_econ.body);
    assert_eq!(r_econ.json()["accepted_deliverables"], 2);
    assert_eq!(r_econ.json()["sovereignty_mode"], "zero_retention");

    let r_emp_econ = http_req(
        addr,
        "GET",
        "/api/economics/summary",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_emp_econ.status, 200, "{}", r_emp_econ.body);

    // 2. Calibrated Triage Classifier
    let r_cls = http_req(
        addr,
        "POST",
        "/api/triage/classify",
        Some(
            &json!({
                "decisions": [
                    {
                        "question": "Urgent invoice approval for Acme customer renewal",
                        "kind": "choice",
                        "options": ["approve invoice", "defer"]
                    },
                    {
                        "question": "maybe unclear?",
                        "kind": "choice",
                        "options": ["yes", "no"]
                    }
                ]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_cls.status, 200, "{}", r_cls.body);
    let decs = r_cls.json()["decisions"].as_array().unwrap().clone();
    assert_eq!(decs[0]["abstain"], false);
    assert_eq!(decs[1]["abstain"], true);

    let r_pri = http_req(
        addr,
        "POST",
        "/api/triage/prioritize",
        Some(
            &json!({
                "items": [
                    { "title": "Routine typo cleanup" },
                    { "title": "Critical production outage security blocker" }
                ]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_pri.status, 200, "{}", r_pri.body);
    assert!(r_pri.json()["prioritized"][0]["question"]
        .as_str()
        .unwrap()
        .contains("Critical"));

    // 3. Verifiable Goal Loops
    let r_goal = http_req(
        addr,
        "POST",
        "/api/goals",
        Some(
            &json!({
                "title": "Zero Open Billing Exceptions",
                "objective": "Clear all billing exceptions",
                "finish_criteria": [{ "metric": "exceptions", "target": 0.0, "current": 2.0, "comparator": "<=" }],
                "max_cycles": 3,
                "max_cost_usd": 2.0
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_goal.status, 201, "{}", r_goal.body);
    let gid = r_goal.json()["goal"]["id"].as_str().unwrap().to_string();

    let r_tick = http_req(
        addr,
        "POST",
        &format!("/api/goals/{gid}/tick"),
        Some(&json!({ "current_values": { "exceptions": 0.0 }, "cost_usd": 0.15, "note": "Resolved" }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_tick.status, 200, "{}", r_tick.body);
    assert_eq!(r_tick.json()["goal"]["status"], "achieved");

    let r_goals = http_req(addr, "GET", "/api/goals", None, Some(&admin_cookie), &[]);
    assert_eq!(r_goals.status, 200);
    assert_eq!(r_goals.json()["goals"].as_array().unwrap().len(), 1);

    // 4. Delegation Audit + 1-click conversion
    let r_aud = http_req(
        addr,
        "POST",
        "/api/delegation/audit",
        Some(
            &json!({
                "title": "Weekly Churn Digest",
                "value_frequency": 2,
                "teachability": 2,
                "verifiability": 2,
                "reversibility": 2,
                "low_personal_taste": 2
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_aud.status, 201, "{}", r_aud.body);
    assert_eq!(r_aud.json()["item"]["tier"], "auto_delegate");
    let aid = r_aud.json()["item"]["id"].as_str().unwrap().to_string();

    let r_conv = http_req(
        addr,
        "POST",
        &format!("/api/delegation/audit/{aid}/convert"),
        Some(&json!({ "cadence": "weekdays" }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_conv.status, 200, "{}", r_conv.body);
    assert_eq!(r_conv.json()["item"]["converted"], true);
}

#[test]
fn team_agents_privilege_guard_precedents_and_signal_triggers() {
    let env = TempEnv::new("team-signals");
    let addr = spawn_test_http(env.cfg.clone());

    let r_setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(r#"{"username":"admin","password":"password-1234","display_name":"Admin"}"#),
        None,
        &[],
    );
    assert_eq!(r_setup.status, 201);
    let admin_cookie = r_setup.session_cookie().unwrap();
    let admin_pid = r_setup.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Create a non-admin member.
    let r_mem = http_req(
        addr,
        "POST",
        "/api/auth/users",
        Some(r#"{"username":"maya","password":"password-1234","role":"member","display_name":"Maya"}"#),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_mem.status, 201);
    let r_mem_login = http_req(
        addr,
        "POST",
        "/api/auth/login",
        Some(r#"{"username":"maya","password":"password-1234"}"#),
        None,
        &[],
    );
    let mem_cookie = r_mem_login.session_cookie().unwrap();

    // 1. Member creates a shared team agent owned by Maya.
    let r_ag = http_req(
        addr,
        "POST",
        "/api/team-agents",
        Some(
            &json!({
                "name": "Renewal Concierge",
                "archetype": "bridge",
                "sharing_tier": "shared_agent",
                "description": "Coordinates renewal handoffs"
            })
            .to_string(),
        ),
        Some(&mem_cookie),
        &[],
    );
    assert_eq!(r_ag.status, 201, "{}", r_ag.body);
    let ag_id = r_ag.json()["agent"]["id"].as_str().unwrap().to_string();

    // Peer agent cannot alter policy or grant privilege -> 403 + tripwire AU3-PRIV-ESC!
    let r_peer_esc = http_req(
        addr,
        "POST",
        &format!("/api/team-agents/{ag_id}/policy"),
        Some(&json!({ "sharing_tier": "private", "grant_role": "admin" }).to_string()),
        Some(&mem_cookie),
        &[("X-Ergon-Role", "peer_agent")],
    );
    assert_eq!(r_peer_esc.status, 403, "{}", r_peer_esc.body);
    let sec_events = tripwire::events_for(&env.cfg.data_dir, "", 20);
    assert!(sec_events.iter().any(|e| e["code"] == "AU3-PRIV-ESC"));

    // Admin can join and runtime donts_policy blocks unauthorized commitments.
    let r_join = http_req(
        addr,
        "POST",
        &format!("/api/team-agents/{ag_id}/join"),
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_join.status, 200, "{}", r_join.body);
    let agents = team_agents::list_team_agents(&env.cfg.data_dir, &admin_pid, true);
    assert!(team_agents::enforce_agent_action_policy(&agents[0], "I wired $10000.", true).is_err());

    // 2. Decision Precedents folded into context/decisions.md & context/brief.md.
    let r_dec = http_req(
        addr,
        "POST",
        "/api/decisions/precedents",
        Some(
            &json!({
                "title": "Require citation on all financial briefs",
                "rationale": "Every number must cite its source ledger line.",
                "scope": "company",
                "category": "quality"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_dec.status, 201, "{}", r_dec.body);

    let r_match = http_req(
        addr,
        "GET",
        "/api/decisions/precedents/match?q=financial%20citation",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_match.status, 200);
    assert_eq!(r_match.json()["matches"].as_array().unwrap().len(), 1);

    let _ = http_req(
        addr,
        "POST",
        "/api/context/synthesize",
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    let admin_dir = env.cfg.data_dir.join("people").join(&admin_pid);
    let dec_md = context_synthesis::read_context_file(&admin_dir, "decisions.md").unwrap();
    assert!(dec_md
        .markdown
        .contains("Require citation on all financial briefs"));
    let brief_md = context_synthesis::read_context_file(&admin_dir, "brief.md").unwrap();
    assert!(brief_md
        .markdown
        .contains("Require citation on all financial briefs"));

    // 3. Signal Triggers
    let r_sig = http_req(
        addr,
        "POST",
        "/api/signals/rules",
        Some(
            &json!({
                "name": "Renewal Alert",
                "event_kind": "renewal_window",
                "action_prompt": "Prepare renewal briefing pack"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_sig.status, 201, "{}", r_sig.body);

    let r_emit = http_req(
        addr,
        "POST",
        "/api/signals/emit",
        Some(
            &json!({
                "event_kind": "renewal_window",
                "summary": "Acme renewal due in 30 days"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_emit.status, 200, "{}", r_emit.body);
    assert_eq!(r_emit.json()["matched_rules"].as_array().unwrap().len(), 1);
}

#[test]
fn interactive_artifacts_evals_readiness_champions_and_artifact_quality() {
    let env = TempEnv::new("art-eval-ready");
    let addr = spawn_test_http(env.cfg.clone());

    let r_setup = http_req(
        addr,
        "POST",
        "/api/auth/setup",
        Some(r#"{"username":"admin","password":"password-1234","display_name":"Admin"}"#),
        None,
        &[],
    );
    assert_eq!(r_setup.status, 201);
    let admin_cookie = r_setup.session_cookie().unwrap();

    // 1. Interactive HTML Artifact + .md twin + CSP header + Annotations + Shared Proposal
    let r_art = http_req(
        addr,
        "POST",
        "/api/artifacts/publish-interactive",
        Some(
            &json!({
                "title": "Q4 Board Brief",
                "markdown": "# Summary\n- Net retention 115%\n<script>alert(1)</script>"
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_art.status, 201, "{}", r_art.body);
    let live_url = r_art.json()["live_url"].as_str().unwrap().to_string();
    let md_url = r_art.json()["markdown_url"].as_str().unwrap().to_string();

    let r_html = http_req(addr, "GET", &live_url, None, Some(&admin_cookie), &[]);
    assert_eq!(r_html.status, 200);
    assert!(r_html
        .headers
        .get("content-security-policy")
        .unwrap()
        .contains("default-src 'none'"));
    assert!(!r_html.body.contains("<script>"));
    assert!(r_html.body.contains("&lt;script&gt;"));

    let r_md = http_req(addr, "GET", &md_url, None, Some(&admin_cookie), &[]);
    assert_eq!(r_md.status, 200);
    assert!(r_md.body.contains("Net retention 115%"));

    let r_ann = http_req(
        addr,
        "POST",
        "/api/deliverables/annotate",
        Some(&json!({ "path": "brief.md", "comment": "Double check churn figure", "target_label": "Summary" }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_ann.status, 201, "{}", r_ann.body);

    let r_prop = http_req(
        addr,
        "POST",
        "/api/proposals/shared",
        Some(&json!({ "title": "Adopt new onboarding flow", "summary": "Cut onboarding time by 35%", "artifact_url": live_url }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_prop.status, 201, "{}", r_prop.body);

    // 2. Private Blind Evals
    let r_ev = http_req(
        addr,
        "POST",
        "/api/management/evals",
        Some(
            &json!({
                "title": "Board Memo Comparison",
                "task_prompt": "Summarize Q4 ARR with citations",
                "candidates": ["Fast Tier", "Deep Tier"]
            })
            .to_string(),
        ),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_ev.status, 201, "{}", r_ev.body);
    let ev_id = r_ev.json()["eval"]["id"].as_str().unwrap().to_string();

    let r_run = http_req(
        addr,
        "POST",
        &format!("/api/management/evals/{ev_id}/run"),
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_run.status, 200, "{}", r_run.body);
    assert_eq!(r_run.json()["eval"]["status"], "blind_ready");
    assert!(!r_run.body.contains("Fast Tier"));
    assert!(!r_run.body.contains("Deep Tier"));

    let r_rev = http_req(
        addr,
        "POST",
        &format!("/api/management/evals/{ev_id}/reveal"),
        Some("{}"),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_rev.status, 200, "{}", r_rev.body);
    assert_eq!(r_rev.json()["eval"]["status"], "revealed");
    assert!(r_rev.json()["eval"]["revealed_winner_model"].is_string());

    // 3. Champions + 6-Dimension Readiness
    let r_champ = http_req(
        addr,
        "POST",
        "/api/management/champions",
        Some(&json!({ "name": "Maya Lin", "role": "Operations", "focus_area": "Billing automation" }).to_string()),
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_champ.status, 201, "{}", r_champ.body);

    let r_ready = http_req(
        addr,
        "GET",
        "/api/management/readiness",
        None,
        Some(&admin_cookie),
        &[],
    );
    assert_eq!(r_ready.status, 200, "{}", r_ready.body);
    assert_eq!(r_ready.json()["dimensions"].as_array().unwrap().len(), 6);
    assert_eq!(r_ready.json()["champions"].as_array().unwrap().len(), 1);

    // 4. Artifact-class quality_bar rules & playbook lifecycle
    let memo_bad = quality_bar::evaluate_artifact_class("Looks good!", "memo", false);
    assert!(!memo_bad.passed);
    let memo_ok = quality_bar::evaluate_artifact_class(
        "# Q4 Memo\nRevenue rose 14% [ledger.csv:L5].",
        "memo",
        false,
    );
    assert!(memo_ok.passed);

    let bt = playbooks::share_breakthrough(
        &env.cfg.data_dir,
        "Invoice Reconciler",
        "Reconciles CSV invoices.",
        "Match settled invoices.",
        Some("finance"),
        vec!["all".into()],
        vec![],
        "admin",
        "Admin",
        None,
    )
    .unwrap();
    assert_eq!(bt.lifecycle_stage, "personal");
    assert!(playbooks::set_playbook_metadata(&env.cfg.data_dir, &bt.id, Some("upgrade"), Some("team_verified")).is_err());
    let _ = playbooks::record_adoption(&env.cfg.data_dir, &bt.id, "maya").unwrap();
    let promoted = playbooks::set_playbook_metadata(
        &env.cfg.data_dir,
        &bt.id,
        Some("upgrade"),
        Some("team_verified"),
    )
    .unwrap();
    assert_eq!(promoted.lifecycle_stage, "team_verified");
    assert_eq!(promoted.build_pattern, "upgrade");
}
