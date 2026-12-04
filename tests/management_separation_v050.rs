//! Integration tests for Ergon v0.50.0 4-layer Management/Employee separation,
//! mutual Ed25519 Hub key pinning, loopback-only Admin IP boundary, and
//! executive multi-agent swarm delegation (`/api/management/delegate`, `/swarms`, `/security`).

use ergon_rs::remote_tunnel::{
    connect_and_serve_node_once, enroll_or_load_identity_pinned, load_or_init_hub_identity,
    start_standalone_tunnel_listener, ws_accept_key,
};
use ergon_rs::server::{is_management_peer_allowed, parse_mgmt_allow_ips};
use ergon_rs::{desktop_control, serve_with_gate, Config};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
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
            .join(format!("mgmtsep-{}-{}-{label}", std::process::id(), id));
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
    stream.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head_str = String::from_utf8_lossy(&raw[..split]);
    let status = head_str
        .lines()
        .next()
        .unwrap_or("")
        .split_whitespace()
        .nth(1)
        .unwrap_or("500")
        .parse::<u16>()
        .unwrap();
    (status, head_str.to_string(), raw[split + 4..].to_vec())
}

#[test]
fn management_ip_boundary_blocks_lan_and_allows_loopback_or_cidr() {
    let empty: Vec<_> = Vec::new();
    assert!(is_management_peer_allowed(
        Some(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))),
        &empty
    ));
    assert!(is_management_peer_allowed(
        Some(IpAddr::V6(Ipv6Addr::LOCALHOST)),
        &empty
    ));
    // IPv4-mapped loopback ::ffff:127.0.0.1 is normalized cleanly
    assert!(is_management_peer_allowed(
        Some("::ffff:127.0.0.1".parse().unwrap()),
        &empty
    ));
    // Corporate LAN IPs are blocked by default!
    assert!(!is_management_peer_allowed(
        Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50))),
        &empty
    ));
    assert!(!is_management_peer_allowed(
        Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 12))),
        &empty
    ));
    assert!(!is_management_peer_allowed(None, &empty));

    // Explicit allowlist grants only matching admin IPs/CIDRs
    let allow = parse_mgmt_allow_ips("100.64.0.10/32, 192.168.50.0/24");
    assert!(is_management_peer_allowed(
        Some("100.64.0.10".parse().unwrap()),
        &allow
    ));
    assert!(is_management_peer_allowed(
        Some("192.168.50.42".parse().unwrap()),
        &allow
    ));
    assert!(!is_management_peer_allowed(
        Some("192.168.51.42".parse().unwrap()),
        &allow
    ));
}

#[test]
fn mutual_ed25519_hub_pinning_accepts_legit_hub_and_rejects_rogue_hub() {
    let hub_env = TempEnv::new("pin-hub");
    let rogue_env = TempEnv::new("rogue-hub");
    let node_env = TempEnv::new("pin-node");

    let hub_id = load_or_init_hub_identity(&hub_env.cfg.data_dir).unwrap();
    let rogue_id = load_or_init_hub_identity(&rogue_env.cfg.data_dir).unwrap();
    assert_ne!(hub_id.ed25519_pubkey_hex, rogue_id.ed25519_pubkey_hex);

    // Start real HTTP Hub to mint + pair pinned node identity via HTTP
    std::fs::create_dir_all(hub_env.cfg.data_dir.join("installers")).unwrap();
    std::env::set_var("ERGON_MODE", "manager");
    let http_addr = spawn_test_http(hub_env.cfg.clone());
    let tok = desktop_control::mint_pair_token(
        &hub_env.cfg.data_dir,
        "default",
        "default",
        "laptop-win",
        Some(300),
    )
    .unwrap();
    let raw_tok = tok["token"].as_str().unwrap();

    // Enrollment with wrong pinned Hub pubkey MUST fail before saving node_identity.json
    let err = enroll_or_load_identity_pinned(
        &node_env.cfg.data_dir,
        &format!("http://{http_addr}"),
        Some(raw_tok),
        "LAPTOP-1",
        Some(&rogue_id.ed25519_pubkey_hex),
    )
    .unwrap_err();
    assert!(err.contains("mismatch"));
    assert!(!ergon_rs::remote_tunnel::NodeIdentity::path(&node_env.cfg.data_dir).exists());

    // Mint fresh token (if needed) and enroll against legitimate Hub pubkey
    let tok2 = desktop_control::mint_pair_token(
        &hub_env.cfg.data_dir,
        "default",
        "default",
        "laptop-win",
        Some(300),
    )
    .unwrap();
    let mut node_ident = enroll_or_load_identity_pinned(
        &node_env.cfg.data_dir,
        &format!("http://{http_addr}"),
        Some(tok2["token"].as_str().unwrap()),
        "LAPTOP-1",
        Some(&hub_id.ed25519_pubkey_hex),
    )
    .unwrap();
    assert_eq!(
        node_ident.hub_pubkey_hex.as_deref(),
        Some(hub_id.ed25519_pubkey_hex.as_str())
    );

    // Legit tunnel listener proves Hub identity signature cleanly
    let legit_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let legit_addr = legit_listener.local_addr().unwrap();
    let stop_legit = Arc::new(AtomicBool::new(false));
    let _legit_jh = start_standalone_tunnel_listener(
        legit_listener,
        hub_env.cfg.data_dir.clone(),
        None,
        stop_legit.clone(),
    );

    // Connect briefly using a stop flag triggered from background thread
    node_ident.hub_url = format!("ws://{legit_addr}");
    let stop_client = Arc::new(AtomicBool::new(false));
    let sc = stop_client.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        sc.store(true, Ordering::Release);
    });
    let ok_res = connect_and_serve_node_once(
        &node_env.cfg.data_dir,
        &node_ident,
        true,
        stop_client,
        ergon_rs::desktop_driver::ActiveChildTracker::new(),
    );
    assert!(ok_res.is_ok(), "legitimate pinned hub tunnel should succeed: {ok_res:?}");
    stop_legit.store(true, Ordering::Release);

    // Simulate a rogue LAN server returning 101 Switching Protocols WITHOUT valid Hub signature
    let rogue_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let rogue_addr = rogue_listener.local_addr().unwrap();
    std::thread::spawn(move || {
        if let Ok((mut s, _)) = rogue_listener.accept() {
            let mut reader = BufReader::new(s.try_clone().unwrap());
            let mut ws_key = String::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':') {
                    if k.trim().eq_ignore_ascii_case("sec-websocket-key") {
                        ws_key = v.trim().to_string();
                    }
                }
            }
            let accept = ws_accept_key(&ws_key);
            let resp = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\nX-Ergon-Hub-Pub: {}\r\nX-Ergon-Hub-Signature: ed25519=deadbeef\r\n\r\n",
                rogue_id.ed25519_pubkey_hex
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    node_ident.hub_url = format!("ws://{rogue_addr}");
    let stop_rogue = Arc::new(AtomicBool::new(false));
    let err = connect_and_serve_node_once(
        &node_env.cfg.data_dir,
        &node_ident,
        true,
        stop_rogue,
        ergon_rs::desktop_driver::ActiveChildTracker::new(),
    )
    .unwrap_err();
    assert!(err.contains("rogue hub rejected"), "unexpected err: {err}");

    std::env::remove_var("ERGON_MODE");
}

#[test]
fn management_delegate_security_and_swarms_list() {
    let env = TempEnv::new("delegate");
    std::env::set_var("ERGON_MODE", "manager");
    let addr = spawn_test_http(env.cfg.clone());

    // Security posture endpoint returns Hub fingerprint & loopback_only boundary
    let (st_sec, _, sec_bytes) = http_req(addr, "GET", "/api/management/security", b"");
    assert_eq!(st_sec, 200);
    let sec: Value = serde_json::from_slice(&sec_bytes).unwrap();
    assert_eq!(sec["ok"], true);
    assert_eq!(sec["edition"], "management");
    assert_eq!(sec["mgmt_ip_boundary"], "loopback_only");
    assert_eq!(sec["network_host_installers_disabled"], true);
    assert!(sec["hub_fingerprint"].as_str().is_some_and(|s| s.len() == 19));

    // Reject empty objective
    let (st_bad, _, _) = http_req(addr, "POST", "/api/management/delegate", br#"{"objective":"  "}"#);
    assert_eq!(st_bad, 400);

    // Delegate an operational company swarm
    let (st_del, _, del_bytes) = http_req(
        addr,
        "POST",
        "/api/management/delegate",
        br#"{"title":"Quarterly Compliance Audit","objective":"Audit Q4 vendor contracts across all workspaces","scope":"audit"}"#,
    );
    assert_eq!(st_del, 201);
    let dv: Value = serde_json::from_slice(&del_bytes).unwrap();
    assert_eq!(dv["ok"], true);
    let sw_id = dv["swarm_id"].as_str().unwrap().to_string();
    assert!(sw_id.starts_with("sw-mgmt-"));
    assert!(dv["members"]["scout"].is_object());
    assert!(dv["members"]["operator"].is_object());
    assert!(dv["members"]["verifier"].is_object());

    // Management swarms endpoint lists the delegated swarm
    let (st_list, _, list_bytes) = http_req(addr, "GET", "/api/management/swarms", b"");
    assert_eq!(st_list, 200);
    let lv: Value = serde_json::from_slice(&list_bytes).unwrap();
    let arr = lv["swarms"].as_array().unwrap();
    assert!(arr.iter().any(|s| s["id"].as_str() == Some(sw_id.as_str())));

    // Audit entry was recorded
    let (st_aud, _, aud_bytes) = http_req(addr, "GET", "/api/management/audit", b"");
    assert_eq!(st_aud, 200);
    let av: Value = serde_json::from_slice(&aud_bytes).unwrap();
    assert!(av["audit"]
        .as_array()
        .is_some_and(|entries| entries.iter().any(|e| e["action"] == "management.delegate")));

    std::env::remove_var("ERGON_MODE");
}
