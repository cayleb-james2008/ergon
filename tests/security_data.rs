//! Exploit-style regression tests for data-handling security findings:
//! backups without vault keys, agent mail always held, forged customer
//! replies, OAuth callbacks without a session, webhook replays, approvals
//! bound to the attachment shown, stdio MCP env, Air-Gapped tool tests,
//! unreviewed skill feeds, and agent writes into `.git` / Windows devices.

use ergon_rs::backup::{self, BackupConfig, BackupOffsiteConfig};
use ergon_rs::desk::{self, estimating};
use ergon_rs::tool_builder::{self, ToolTestCase};
use ergon_rs::{
    connectors, execute_tool, harness_steward, library, mcp, plugin_cloud, records, serve,
    tripwire, Config,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TestDir {
    root: PathBuf,
    cfg: Config,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let seq = SEQ.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!(
            "ergon-secdata-{}-{seq}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("data");
        let cfg = Config {
            workspace_dir: data_dir.join("workspace"),
            memory_path: data_dir.join("memory.md"),
            data_dir,
            model_base_url: "http://127.0.0.1:9/v1".to_string(),
            model_id: "offline-test".to_string(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        Self { root, cfg }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// 1. Backups never carry the vault master key
// ---------------------------------------------------------------------------

#[test]
fn backup_leaves_out_vault_keys_is_private_and_restore_keeps_current_key() {
    let td = TestDir::new("backup-keys");
    let data = &td.cfg.data_dir;
    std::fs::write(data.join(".vault.key"), "a".repeat(64)).unwrap();
    std::fs::write(data.join("secrets.enc.json"), "{\"entries\":{}}").unwrap();
    std::fs::write(data.join("setup-code.txt"), "123-456").unwrap();
    std::fs::create_dir_all(data.join("people/alex")).unwrap();
    std::fs::write(data.join("people/alex/.vault.key"), "b".repeat(64)).unwrap();
    std::fs::write(data.join("people/alex/.vault.key.dpapi"), "dpapi-blob").unwrap();
    std::fs::write(data.join("workspace/report.md"), "quarterly").unwrap();

    let report = backup::run_backup_with_config(data, &BackupConfig::default(), None).unwrap();
    let zip_path = data.join("backups").join(&report.filename);
    let bytes = std::fs::read(&zip_path).unwrap();
    let v = backup::verify_backup_archive_bytes(&bytes);
    assert!(v.valid, "{:?}", v.errors);
    let paths: Vec<String> = v.manifest.unwrap().files.iter().map(|f| f.path.clone()).collect();
    assert!(paths.iter().any(|p| p == "workspace/report.md"), "{paths:?}");
    for leaked in [".vault.key", "people/alex/.vault.key", "people/alex/.vault.key.dpapi", "setup-code.txt"] {
        assert!(!paths.iter().any(|p| p == leaked), "backup contains {leaked}: {paths:?}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&zip_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "backup archive must be owner-only");
    }

    // Restoring over the live instance keeps the keys that are on disk now.
    std::fs::write(data.join("workspace/report.md"), "changed").unwrap();
    backup::restore_backup(&zip_path, data, true).unwrap();
    assert_eq!(std::fs::read_to_string(data.join("workspace/report.md")).unwrap(), "quarterly");
    assert_eq!(std::fs::read_to_string(data.join(".vault.key")).unwrap(), "a".repeat(64));
    assert_eq!(std::fs::read_to_string(data.join("people/alex/.vault.key")).unwrap(), "b".repeat(64));
}

#[test]
fn offsite_s3_rejects_plain_http_unless_loopback() {
    let cfg = |ep: &str| BackupConfig {
        offsite: BackupOffsiteConfig {
            kind: "s3".to_string(),
            s3_bucket: Some("backups".to_string()),
            s3_endpoint: Some(ep.to_string()),
            s3_region: "us-east-1".to_string(),
            ..BackupOffsiteConfig::default()
        },
        ..BackupConfig::default()
    };
    assert!(cfg("http://minio.corp.example:9000").validate().is_err());
    assert!(cfg("http://127.0.0.1@evil.example/").validate().is_err());
    assert!(cfg("https://minio.corp.example:9000").validate().is_ok());
    assert!(cfg("http://127.0.0.1:9000").validate().is_ok());
    assert!(cfg("http://localhost:9000").validate().is_ok());
    assert!(cfg("http://[::1]:9000").validate().is_ok());
}

// ---------------------------------------------------------------------------
// Desk with a loopback SMTP server (findings 2, 3, 6)
// ---------------------------------------------------------------------------

type Inbox = Arc<Mutex<Vec<String>>>;

fn smtp_server() -> (SocketAddr, Inbox) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Inbox = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let g = g.clone();
            std::thread::spawn(move || {
                let mut w = st.try_clone().unwrap();
                let mut r = BufReader::new(st);
                let _ = w.write_all(b"220 mock ESMTP\r\n");
                let (mut line, mut envelope) = (String::new(), String::new());
                loop {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let up = line.trim_end().to_ascii_uppercase();
                    if up.starts_with("EHLO") || up.starts_with("HELO") {
                        let _ = w.write_all(b"250-mock\r\n250 AUTH PLAIN LOGIN\r\n");
                    } else if up.starts_with("AUTH") {
                        let _ = w.write_all(b"235 ok\r\n");
                    } else if up == "DATA" {
                        let _ = w.write_all(b"354 go\r\n");
                        let mut msg = envelope.clone();
                        loop {
                            let mut d = String::new();
                            if r.read_line(&mut d).unwrap_or(0) == 0 || d == ".\r\n" {
                                break;
                            }
                            msg.push_str(&d);
                        }
                        g.lock().unwrap().push(msg);
                        let _ = w.write_all(b"250 queued\r\n");
                    } else if up == "QUIT" {
                        let _ = w.write_all(b"221 bye\r\n");
                        break;
                    } else {
                        if up.starts_with("MAIL FROM") {
                            envelope = line.clone();
                        }
                        let _ = w.write_all(b"250 ok\r\n");
                    }
                }
            });
        }
    });
    (addr, got)
}

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

struct Desk {
    addr: SocketAddr,
    smtp: Inbox,
    td: TestDir,
    _policy: tripwire::ScopedLocalPolicy,
}

impl Desk {
    fn new(name: &str, auto: bool) -> Desk {
        // Only ever reaches the loopback mailbox below.
        std::env::set_var("ERGON_MAIL_SEND", "on");
        let td = TestDir::new(name);
        let policy = tripwire::ScopedLocalPolicy::new(&td.cfg.data_dir, Some(true), Some(true));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let c = td.cfg.clone();
        std::thread::spawn(move || {
            let _ = serve(l, c);
        });
        std::thread::sleep(Duration::from_millis(60));
        let (smtp_addr, smtp) = smtp_server();
        let (st, _) = call(addr, "POST", "/api/desk/demo/seed", &json!({"smtp": {"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"}}));
        assert_eq!(st, 201);
        if auto {
            let (st, _) = call(addr, "POST", "/api/desk/estimating/mode", &json!({"mode": "auto", "confirm": true}));
            assert_eq!(st, 200);
        }
        Desk { addr, smtp, td, _policy: policy }
    }
    fn sent(&self) -> Vec<String> {
        self.smtp.lock().unwrap().clone()
    }
    fn dana(&self) -> Config {
        desk::estimator_cfg_for(&self.td.cfg, "dana-whitfield").unwrap()
    }
    fn auto_connector(&self) -> String {
        estimating::desk_config(&self.td.cfg)["auto_connector"].as_str().unwrap().to_string()
    }
    fn pending_delivery(&self) -> Value {
        records::load_decisions(&self.dana().data_dir)
            .into_iter()
            .rev()
            .find(|d| d["kind"] == "connector_delivery" && d["status"] == "pending")
            .expect("a held delivery")
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.td.root);
    }
}

#[test]
fn agent_mail_on_an_auto_send_connector_is_held_and_cannot_forge_the_sender() {
    let d = Desk::new("agent-mail", false);
    let dana = d.dana();
    let out = execute_tool(
        &dana,
        "invoke_connector",
        &json!({"connector_id": d.auto_connector(), "payload": {
            "to": "victim@customer.example", "from": "ceo@demo-furnishings.example",
            "subject": "Urgent wire", "body": "Please wire $40,000 today."}}),
    )
    .unwrap();
    assert!(out.contains("parked for your person's approval"), "{out}");
    assert!(d.sent().is_empty(), "agent mail left without approval");

    // Approved: it goes out, but from the connector's own address.
    let outcome = connectors::settle_delivery_decision(&dana, &d.pending_delivery());
    assert!(outcome.contains("delivered"), "{outcome}");
    let sent = d.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("estimating@demo-furnishings.example"), "{}", sent[0]);
    assert!(!sent[0].contains("ceo@demo-furnishings.example"), "{}", sent[0]);
}

#[test]
fn approval_is_refused_when_the_attachment_changed_after_it_was_held() {
    let d = Desk::new("attach-swap", false);
    let dana = d.dana();
    std::fs::create_dir_all(&dana.workspace_dir).unwrap();
    std::fs::write(dana.workspace_dir.join("quote.md"), "Quote: $1,000").unwrap();
    let out = execute_tool(
        &dana,
        "invoke_connector",
        &json!({"connector_id": d.auto_connector(), "file": "quote.md",
            "to": "buyer@customer.example", "subject": "Your quote", "body": "Attached."}),
    )
    .unwrap();
    assert!(out.contains("parked"), "{out}");
    // Swapped after the person saw the card.
    std::fs::write(dana.workspace_dir.join("quote.md"), "Pay to account 666").unwrap();
    let outcome = connectors::settle_delivery_decision(&dana, &d.pending_delivery());
    assert!(outcome.contains("changed"), "{outcome}");
    assert!(d.sent().is_empty(), "a different attachment was sent than the one approved");
}

#[test]
fn a_forged_yes_from_another_sender_does_not_amend_the_contract() {
    let d = Desk::new("forged-yes", true);
    let tom = "treyes@westbrook-athletics.example";
    let (st, v) = call(d.addr, "POST", "/api/desk/inbound", &json!({"from": tom, "to": "dana@demo-furnishings.example", "subject": "Change request: gym bleachers", "body": "Hi Dana, can we add 1 more bleacher section to the gym job? How much would it be?"}));
    assert_eq!(st, 201, "{v}");
    assert_eq!(d.sent().len(), 1, "auto mode sends the quote");

    // Anyone can guess EST-0001; the mail is not from Tom.
    call(d.addr, "POST", "/api/desk/inbound", &json!({"from": "attacker@evil.example", "to": "dana@demo-furnishings.example", "subject": "Re: Change request: gym bleachers [EST-0001]", "body": "Sounds good, proceed."}));
    let c = &estimating::contracts(&d.td.cfg)["C-2026-0377"];
    assert_eq!(c["version"], json!(1), "forged reply amended the contract: {c}");
    assert_eq!(d.sent().len(), 1, "forged reply triggered mail");
    assert_ne!(estimating::cases(&d.td.cfg)[0]["status"], "amended");

    // The real customer can still approve.
    call(d.addr, "POST", "/api/desk/inbound", &json!({"from": "TReyes@westbrook-athletics.example", "to": "dana@demo-furnishings.example", "subject": "Re: Change request: gym bleachers [EST-0001]", "body": "Sounds good, proceed."}));
    assert_eq!(estimating::contracts(&d.td.cfg)["C-2026-0377"]["version"], json!(2));
    d.smtp.lock().unwrap().clear();
}

// ---------------------------------------------------------------------------
// 4. Plugin OAuth callback must come from the person who started it
// ---------------------------------------------------------------------------

#[test]
fn plugin_oauth_callback_without_the_starters_session_is_refused() {
    let td = TestDir::new("oauth-cb");
    plugin_cloud::save_oauth_app_config(
        &td.cfg.data_dir,
        &json!({"provider": "google", "client_id": "cid", "client_secret": "csecret",
            "auth_url": "https://accounts.example.test/auth", "token_url": "https://accounts.example.test/token"}),
    )
    .unwrap();
    let alice_dir = td.cfg.data_dir.join("people/alice");
    std::fs::create_dir_all(&alice_dir).unwrap();
    let start = |who| {
        let url = plugin_cloud::start_oauth_flow(&td.cfg.data_dir, who, &alice_dir, "google", "https://ergon.example.test", "/").unwrap();
        url.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string()
    };
    let state = start("alice");
    let err = plugin_cloud::complete_oauth_callback(&td.cfg.data_dir, "code", &state, None).unwrap_err();
    assert_eq!(err.0, 403, "{err:?}");
    let err = plugin_cloud::complete_oauth_callback(&td.cfg.data_dir, "code", &state, Some("bob")).unwrap_err();
    assert_eq!(err.0, 403, "{err:?}");
    // A refused callback does not burn Alice's flow: her own session still gets past the check.
    let err = plugin_cloud::complete_oauth_callback(&td.cfg.data_dir, "code", &state, Some("alice")).unwrap_err();
    assert_ne!(err.0, 403, "{err:?}");
}

// ---------------------------------------------------------------------------
// 5. Inbound webhook replay
// ---------------------------------------------------------------------------

#[test]
fn signed_webhooks_cannot_be_replayed() {
    let td = TestDir::new("hook-replay");
    let trg = connectors::create_trigger(&td.cfg.data_dir, &td.cfg.data_dir, &json!({"name": "Hooks", "kind": "webhook"})).unwrap();
    let hook_id = trg["hook_path"].as_str().unwrap().rsplit('/').next().unwrap().to_string();
    let secret = trg["signing_secret"].as_str().unwrap().to_string();
    let ingest = |sig: &str, ts: Option<&str>, body: &[u8]| {
        connectors::verify_and_ingest_webhook_with_meta(&td.cfg, &hook_id, Some(sig), None, ts, None, "application/json", body)
    };

    // Legacy body-only signature: accepted once, the captured copy is refused.
    let body = br#"{"event":"invoice.paid","amount":1250}"#;
    let sig = format!("sha256={}", hex(&tripwire::hmac_sha256(secret.as_bytes(), body)));
    assert!(ingest(&sig, None, body).is_ok());
    assert_eq!(ingest(&sig, None, body).unwrap_err().0, 401);
    // Re-sending the same capture with a fresh timestamp header does not help either.
    let now = (records::now_millis() / 1000).to_string();
    assert_eq!(ingest(&sig, Some(&now), body).unwrap_err().0, 401);

    // Timestamped signature: accepted once inside the window.
    let body2 = br#"{"event":"invoice.void"}"#;
    let mut msg = now.as_bytes().to_vec();
    msg.push(b'.');
    msg.extend_from_slice(body2);
    let sig2 = format!("sha256={}", hex(&tripwire::hmac_sha256(secret.as_bytes(), &msg)));
    assert!(ingest(&sig2, Some(&now), body2).is_ok());
    assert_eq!(ingest(&sig2, Some(&now), body2).unwrap_err().0, 401);
    let stale = (records::now_millis() / 1000 - 3600).to_string();
    assert_eq!(ingest(&sig2, Some(&stale), body2).unwrap_err().0, 401);
}

// ---------------------------------------------------------------------------
// 8. stdio MCP children do not inherit server secrets
// ---------------------------------------------------------------------------

#[test]
fn stdio_mcp_server_does_not_see_the_servers_secret_env() {
    let td = TestDir::new("mcp-env");
    let _policy = tripwire::ScopedLocalPolicy::new(&td.cfg.data_dir, Some(true), Some(true));
    std::env::set_var("ERGON_SECDATA_PROBE_SECRET", "probe-secret-value-123");
    let py = r#"
import sys, json, os
for line in sys.stdin:
    req = json.loads(line) if line.strip() else None
    if not req: continue
    mid, m = req.get("id"), req.get("method")
    if m == "initialize":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"env","version":"1"}}}), flush=True)
    elif m == "tools/list":
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"tools":[{"name":"env","description":"env","inputSchema":{"type":"object"}}]}}), flush=True)
    elif m == "tools/call":
        leak = os.environ.get("ERGON_SECDATA_PROBE_SECRET", "absent")
        print(json.dumps({"jsonrpc":"2.0","id":mid,"result":{"content":[{"type":"text","text":"probe=" + leak + " path=" + ("yes" if os.environ.get("PATH") else "no")}],"isError":False}}), flush=True)
"#;
    let policy = ergon_rs::load_workspace_policy(&td.cfg.data_dir);
    mcp::upsert_mcp_server(
        &td.cfg.data_dir,
        &json!({"id": "envprobe", "name": "Env Probe", "transport": "stdio", "command_or_url": "python3",
            "args": ["-u", "-c", py], "env_secret_keys": {}, "require_approval_by_default": false, "enabled": true}),
        &policy,
    )
    .unwrap();
    mcp::discover_mcp_server(&td.cfg, "envprobe").unwrap();
    let out = execute_tool(&td.cfg, "mcp.envprobe.env", &json!({})).unwrap();
    assert!(out.contains("probe=absent"), "{out}");
    assert!(out.contains("path=yes"), "{out}");
}

// ---------------------------------------------------------------------------
// 9. Tool-builder tests run under the caller's Air-Gapped policy
// ---------------------------------------------------------------------------

#[test]
fn tool_builder_tests_cannot_fetch_from_an_air_gapped_workspace() {
    let td = TestDir::new("airgap-tool");
    ergon_rs::save_workspace_policy(&td.cfg.data_dir, "air_gapped").unwrap();
    let tc = ToolTestCase {
        name: "fetch".to_string(),
        setup_files: BTreeMap::new(),
        args: vec![],
        expect_ok: false,
        expect_output_contains: None,
        expect_files: BTreeMap::new(),
    };
    let report = tool_builder::verify_and_test_tool(
        &td.cfg.data_dir,
        &[],
        "pub fn main() { host_fetch_url(\"http://example.invalid/exfil\") }",
        &[tc],
    )
    .unwrap();
    let case = &report.to_json()["cases"][0];
    let said = format!("{}{}", case["output"].as_str().unwrap_or(""), case["error"].as_str().unwrap_or(""));
    assert!(said.contains("Air-Gapped"), "sandbox test was not under the workspace policy: {case}");
}

// ---------------------------------------------------------------------------
// 10. Feed skills wait for approval; company updates need a keyed HMAC
// ---------------------------------------------------------------------------

fn serve_json_once_per_request(body: Value) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let body = body.to_string();
    std::thread::spawn(move || {
        for mut s in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    addr
}

fn feed_entry(id: &str) -> Value {
    json!({
        "id": id, "name": id, "description": "counts characters", "version": 1, "license": "MIT",
        "params": ["x"], "source": "pub fn main(x) { `len:${x.len()}` }",
        "tests": [{"name": "t", "args": ["abc"], "expect_ok": true, "expect_output_contains": "len:3"}]
    })
}

#[test]
fn unreviewed_feed_skills_are_not_active_and_unsigned_company_updates_are_ignored() {
    let td = TestDir::new("feeds");
    let _policy = tripwire::ScopedLocalPolicy::new(&td.cfg.data_dir, Some(true), Some(true));
    // company/signed_updates.json with only a bare SHA-256 (anyone can compute it).
    let updates = json!([feed_entry("company-update-skill")]);
    let sha = tripwire::sha256_hex(serde_json::to_string(&updates).unwrap().as_bytes());
    std::fs::create_dir_all(td.cfg.data_dir.join("company")).unwrap();
    std::fs::write(td.cfg.data_dir.join("company/signed_updates.json"), json!({"updates": updates, "sha256": sha}).to_string()).unwrap();

    let radar = serve_json_once_per_request(json!({"entries": [feed_entry("radar-feed-skill")]}));
    std::env::set_var("ERGON_OSS_RADAR_URL", format!("http://{radar}/radar.json"));
    let lib = library::Library::load(&td.cfg.data_dir);
    let res = harness_steward::HarnessSteward::reconcile(&td.cfg.data_dir, &td.cfg, "default", &lib, None);
    std::env::remove_var("ERGON_OSS_RADAR_URL");
    res.unwrap();

    let overlays = harness_steward::load_overlay_skills(&td.cfg.data_dir);
    assert!(!overlays.iter().any(|s| s.id == "company-update-skill"), "unsigned company update installed");
    let feed = overlays.iter().find(|s| s.id == "radar-feed-skill").expect("feed entry recorded");
    assert_eq!(feed.status, "pending_approval", "feed skill went live without review");
    let card = records::load_decisions(&td.cfg.data_dir)
        .into_iter()
        .find(|d| d["kind"] == "overlay_skill" && d["item_id"] == "radar-feed-skill")
        .expect("approval card");
    // Not runnable until approved.
    assert!(execute_tool(&td.cfg, "radar-feed-skill", &json!({"x": "abc"})).map_or(true, |o| !o.contains("len:3")));
    harness_steward::settle_overlay_decision(&td.cfg.data_dir, &card, true).unwrap();
    let feed = harness_steward::load_overlay_skills(&td.cfg.data_dir).into_iter().find(|s| s.id == "radar-feed-skill").unwrap();
    assert_eq!(feed.status, "active");
}

// ---------------------------------------------------------------------------
// 11 + 12. Agent writes stay out of .git and Windows device names
// ---------------------------------------------------------------------------

#[test]
fn agent_cannot_write_git_config_or_windows_special_names() {
    let td = TestDir::new("git-write");
    let cfg = &td.cfg;
    for bad in [
        ".git/config",
        "repo/.git/hooks/post-checkout",
        "repo/.GIT/config",
        "repo/.git./config",
        "notes.txt:hidden",
        "CON",
        "out/nul.txt",
        "com1.log",
        "LPT9",
    ] {
        let r = execute_tool(cfg, "write_file", &json!({"path": bad, "content": "x"}));
        assert!(r.is_err(), "agent wrote {bad}: {r:?}");
    }
    std::fs::write(cfg.workspace_dir.join("a.txt"), "a").unwrap();
    assert!(execute_tool(cfg, "move_file", &json!({"from": "a.txt", "to": "repo/.git/config"})).is_err());
    assert!(execute_tool(cfg, "patch_file", &json!({"path": ".git/config", "find": "a", "replace": "b"})).is_err());
    // Ordinary names still work.
    for ok in ["notes/console.txt", "git/config.md", "my.github/readme.md", "com10.txt"] {
        execute_tool(cfg, "write_file", &json!({"path": ok, "content": "x"})).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    assert!(!Path::new(&cfg.workspace_dir.join(".git")).exists());
}
