//! Integration tests for Ergon's evolving companion identity (seeded default,
//! self-shaping via `update_identity`, user naming & protection, and `/api/identity`).

use ergon_rs::{
    agent_identity, execute_tool_full, library, serve_with_gate, system_prompt, Config, ToolCtx,
};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    root: PathBuf,
    cfg: Config,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let root = base
            .join("test-data")
            .join(format!("identity-{}-{}-{label}", std::process::id(), id));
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

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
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

fn http_req(addr: SocketAddr, method: &str, path: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).unwrap();
    stream.write_all(body).unwrap();
    stream.flush().unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .unwrap_or(raw.len());
    let head_str = String::from_utf8_lossy(&raw[..split]);
    let status = head_str
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let body_bytes = if split + 4 <= raw.len() {
        raw[split + 4..].to_vec()
    } else {
        Vec::new()
    };
    (status, head_str.to_string(), body_bytes)
}

#[test]
fn bootstrap_seeds_non_ergon_identity_and_user_api_persists_with_protection() {
    let tmp = TempDir::new("http");
    let addr = spawn_test_http(tmp.cfg.clone());

    // 1. Fresh workspace boots with a non-"Ergon" seeded companion synced to main_thread.title.
    let (st_boot, _, boot_bytes) = http_req(addr, "GET", "/api/session/bootstrap", b"");
    assert_eq!(st_boot, 200);
    let boot: Value = serde_json::from_slice(&boot_bytes).unwrap();
    let seed_name = boot["identity"]["name"].as_str().unwrap().to_string();
    assert!(!seed_name.is_empty());
    assert!(!seed_name.eq_ignore_ascii_case("ergon"));
    assert_eq!(boot["identity"]["named_by"].as_str(), Some("seed"));
    assert_eq!(boot["main_thread"]["title"].as_str(), Some(seed_name.as_str()));

    // Repeated bootstrap returns the exact same seeded identity (stable across reloads).
    let (st_boot2, _, boot2_bytes) = http_req(addr, "GET", "/api/session/bootstrap", b"");
    assert_eq!(st_boot2, 200);
    let boot2: Value = serde_json::from_slice(&boot2_bytes).unwrap();
    assert_eq!(boot2["identity"]["name"].as_str(), Some(seed_name.as_str()));

    // 2. PUT /api/identity lets user name and tune the companion and updates main_thread.title.
    let (st_put, _, put_bytes) = http_req(
        addr,
        "PUT",
        "/api/identity",
        br#"{"name":"Ada","tagline":"Direct research partner","tone":"analytical","personality":"Clear, sharp, and cites sources.","traits":["Exact","Plainspoken"]}"#,
    );
    assert_eq!(st_put, 200);
    let put_v: Value = serde_json::from_slice(&put_bytes).unwrap();
    assert_eq!(put_v["identity"]["name"].as_str(), Some("Ada"));
    assert_eq!(put_v["identity"]["named_by"].as_str(), Some("user"));
    assert_eq!(put_v["identity"]["tone"].as_str(), Some("analytical"));

    let (st_boot3, _, boot3_bytes) = http_req(addr, "GET", "/api/session/bootstrap", b"");
    assert_eq!(st_boot3, 200);
    let boot3: Value = serde_json::from_slice(&boot3_bytes).unwrap();
    assert_eq!(boot3["main_thread"]["title"].as_str(), Some("Ada"));

    // 3. Invalid names (blank or banned) are rejected with 400.
    let (st_bad1, _, _) = http_req(addr, "PUT", "/api/identity", br#"{"name":"   "}"#);
    assert_eq!(st_bad1, 400);
    let (st_bad2, _, _) = http_req(addr, "PUT", "/api/identity", br#"{"name":"Rune"}"#);
    assert_eq!(st_bad2, 400);

    // 4. Reroll picks a different starter companion and resets named_by to seed.
    let (st_reroll, _, reroll_bytes) = http_req(addr, "POST", "/api/identity/reroll", b"{}");
    assert_eq!(st_reroll, 200);
    let reroll_v: Value = serde_json::from_slice(&reroll_bytes).unwrap();
    let reroll_name = reroll_v["identity"]["name"].as_str().unwrap();
    assert_ne!(reroll_name, "Ada");
    assert_eq!(reroll_v["identity"]["named_by"].as_str(), Some("seed"));
}

#[test]
fn update_identity_tool_shapes_personality_and_injects_into_system_prompt() {
    let tmp = TempDir::new("tool");
    let lib = Arc::new(Mutex::new(library::Library::default()));
    let ctx = ToolCtx {
        library: lib,
        root_data_dir: tmp.cfg.data_dir.clone(),
        person_id: "default".to_string(),
    };

    let seed = agent_identity::load_or_init(&tmp.cfg.data_dir, &ctx.person_id);
    assert!(!seed.name.eq_ignore_ascii_case("ergon"));

    // Agent self-names and evolves traits via update_identity tool.
    let out1 = execute_tool_full(
        &tmp.cfg,
        &ctx,
        "update_identity",
        &json!({
            "name": "Clover",
            "tagline": "Quiet workflow strategist",
            "add_traits": ["Dry humor"],
        }),
    )
    .unwrap();
    let v1: Value = serde_json::from_str(&out1).unwrap();
    assert_eq!(v1["identity"]["name"].as_str(), Some("Clover"));
    assert_eq!(v1["identity"]["named_by"].as_str(), Some("agent"));

    // System prompt reflects the companion's evolving name and personality.
    let prompt = system_prompt(&tmp.cfg, &[]);
    assert!(prompt.starts_with("You are Clover, a personal AI agent"));
    assert!(prompt.contains("Quiet workflow strategist"));
    assert!(prompt.contains("Dry humor"));

    // When the user gives a name via chat (source: "user"), subsequent agent self-updates preserve it.
    let _ = execute_tool_full(
        &tmp.cfg,
        &ctx,
        "update_identity",
        &json!({
            "name": "Bramble",
            "source": "user",
        }),
    )
    .unwrap();
    let out2 = execute_tool_full(
        &tmp.cfg,
        &ctx,
        "update_identity",
        &json!({
            "name": "Overwriter",
            "personality": "Grounded teammate who checks spreadsheets carefully.",
            "add_traits": ["Exact totals"],
        }),
    )
    .unwrap();
    let v2: Value = serde_json::from_str(&out2).unwrap();
    assert_eq!(v2["identity"]["name"].as_str(), Some("Bramble"));
    assert_eq!(v2["identity"]["named_by"].as_str(), Some("user"));
    assert!(!v2["notes"].as_array().unwrap().is_empty());
    let prompt2 = system_prompt(&tmp.cfg, &[]);
    assert!(prompt2.starts_with("You are Bramble, a personal AI agent"));
    assert!(prompt2.contains("Exact totals"));
}
