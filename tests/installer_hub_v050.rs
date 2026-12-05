//! Integration tests for Ergon v0.50 one-download Host/Employee/Phone installer hub & service modes.

use ergon_rs::service::{render_systemd_unit, render_windows_sc_commands, ServiceConfig};
use ergon_rs::{desktop_control, serve_with_gate, Config};
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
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
            .join(format!("insthub-{}-{}-{label}", std::process::id(), id));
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
fn service_config_propagates_manager_mode() {
    let mgr_cfg = ServiceConfig {
        service_name: "ErgonService".to_string(),
        display_name: "Ergon Personal Agent Server".to_string(),
        description: "Ergon host".to_string(),
        exe_path: PathBuf::from(r"C:\Program Files\Ergon\ergon.exe"),
        data_dir: PathBuf::from(r"C:\ProgramData\Ergon\data"),
        host: "0.0.0.0".to_string(),
        port: 8787,
        system_wide: true,
        mode: "manager".to_string(),
    };
    let sc = render_windows_sc_commands(&mgr_cfg).unwrap();
    assert!(sc[0][3].contains("--mode manager"));
    let unit = render_systemd_unit(&mgr_cfg).unwrap();
    assert!(unit.contains("ERGON_MODE=manager"));
    assert!(unit.contains("--mode manager"));
}

#[test]
fn installer_hub_enforces_tokens_and_renders_host_and_employee_scripts() {
    let tmp = TempDir::new("hub");
    std::fs::create_dir_all(tmp.cfg.data_dir.join("installers")).unwrap();
    let fake_pe = b"MZfake-ergon-win64-test-binary";
    std::fs::write(tmp.cfg.data_dir.join("installers").join("ergon.exe"), fake_pe).unwrap();

    // Missing / bogus token is refused before serving scripts or binary.
    let addr = spawn_test_http(tmp.cfg.clone());
    let (st_bad_win, _, _) = http_req(addr, "GET", "/api/install/windows?token=bogus", b"");
    assert_eq!(st_bad_win, 401);
    let (st_bad_exe, _, _) = http_req(addr, "GET", "/api/install/ergon.exe?token=ergd_deadbeef", b"");
    assert_eq!(st_bad_exe, 401);

    // Mint an installer bundle directly with local loopback manager access (ERGON_MODE=manager).
    std::env::set_var("ERGON_MODE", "manager");
    let (st_mint, _, mint_body) = http_req(
        addr,
        "POST",
        "/api/management/installer/token",
        br#"{"label":"win11-e2e","port":8787}"#,
    );
    assert_eq!(st_mint, 200);
    let mv: Value = serde_json::from_slice(&mint_body).unwrap();
    assert_eq!(mv["ok"], true);
    assert_eq!(mv["windows_binary_ready"], true);
    assert!(mv["hub_pubkey_hex"].as_str().is_some_and(|s| s.len() >= 32));
    assert!(mv["installers"].get("windows_host_url").is_none());
    assert!(mv["installers"].get("windows_host_exe_url").is_none());
    let token = mv["token"].as_str().unwrap();
    assert!(desktop_control::is_active_pair_token(&tmp.cfg.data_dir, token));

    // One pasteable pairing code carries hub address, token and key; the employee port never
    // equals the hub's own port (an employee can share the hub computer).
    let code = mv["pairing_code"].as_str().expect("pairing_code");
    assert!(code.starts_with("ergonpair1."), "{code}");
    assert!(!code.contains(['=', '+', '/', ' ']), "{code}");
    let hub_port: u16 = addr.port();
    let employee_port = mv["employee_port"].as_u64().expect("employee_port") as u16;
    assert_ne!(employee_port, hub_port, "employee port must not collide with the hub port");
    let (st_mint2, _, mint_body2) = http_req(
        addr,
        "POST",
        "/api/management/installer/token",
        format!(r#"{{"label":"same-pc","port":{hub_port}}}"#).as_bytes(),
    );
    assert_eq!(st_mint2, 200);
    let mv2: Value = serde_json::from_slice(&mint_body2).unwrap();
    assert_ne!(mv2["employee_port"].as_u64().unwrap() as u16, hub_port);
    assert!(
        !mv["hub_url"].as_str().unwrap_or("").contains("127.0.0.1")
            || mv["hub_urls"].as_array().is_some_and(|a| a.len() == 1),
        "loopback hub_url must not lead when a reachable address exists: {}",
        mv["hub_url"]
    );

    // Employee PowerShell script downloads staged exe + registers ErgonService + ErgonNodeAgent pinned to hub_pubkey_hex.
    let (st_emp, _, emp_bytes) = http_req(
        addr,
        "GET",
        &format!("/api/install/windows?token={token}&role=employee&port=8787"),
        b"",
    );
    assert_eq!(st_emp, 200);
    let emp_ps1 = String::from_utf8(emp_bytes).unwrap();
    assert!(emp_ps1.contains("node-agent --enroll"));
    assert!(emp_ps1.contains("--hub-pubkey"));
    assert!(emp_ps1.contains("ErgonNodeAgent"));
    assert!(emp_ps1.contains("ERGON_MODE=employee"));

    // Network download of role=host or role=manager MUST be blocked (403 Forbidden).
    let (st_host_ps, _, _) = http_req(
        addr,
        "GET",
        &format!("/api/install/windows?token={token}&role=host&port=8787"),
        b"",
    );
    assert_eq!(st_host_ps, 403);
    let (st_host_exe, _, _) = http_req(
        addr,
        "GET",
        &format!("/api/install/Ergon-Setup.exe?token={token}&role=manager&port=8787"),
        b"",
    );
    assert_eq!(st_host_exe, 403);

    // Staged ergon.exe serves exact bytes with active token.
    let (st_exe, exe_hdr, exe_bytes) = http_req(
        addr,
        "GET",
        &format!("/api/install/ergon.exe?token={token}"),
        b"",
    );
    assert_eq!(st_exe, 200);
    assert!(exe_hdr.contains("filename=\"ergon.exe\""));
    assert_eq!(exe_bytes.as_slice(), fake_pe);

    // Stage fake Ergon-Setup.exe and verify /api/install/Ergon-Setup.exe appends ERGONCFG1 trailer.
    let fake_setup = b"MZ\x90\x00FAKE_SETUP_EXE_PAYLOAD";
    std::fs::write(tmp.cfg.data_dir.join("installers").join("Ergon-Setup.exe"), fake_setup).unwrap();
    let (st_setup_401, _, _) = http_req(addr, "GET", "/api/install/Ergon-Setup.exe", b"");
    assert_eq!(st_setup_401, 401);
    let (st_setup, setup_hdr, setup_bytes) = http_req(
        addr,
        "GET",
        &format!("/api/install/Ergon-Setup.exe?token={token}&role=employee&port=8787"),
        b"",
    );
    assert_eq!(st_setup, 200);
    assert!(setup_hdr.contains("filename=\"Ergon-Setup.exe\""));
    assert!(setup_bytes.starts_with(fake_setup));
    assert!(setup_bytes.ends_with(b"ERGONCFG1"));
    let len_off = setup_bytes.len() - 9 - 4;
    let json_len = u32::from_le_bytes(setup_bytes[len_off..len_off + 4].try_into().unwrap()) as usize;
    let trailer_v: Value =
        serde_json::from_slice(&setup_bytes[len_off - json_len..len_off]).unwrap();
    assert_eq!(trailer_v["role"].as_str(), Some("employee"));
    assert_eq!(trailer_v["pair_token"].as_str(), Some(token));
    assert_eq!(trailer_v["port"].as_u64(), Some(8787));

    // Enrolling via POST /api/desktop/pair preserves pubkey_hex and offline enrolled nodes
    // report status="offline" and return 503 instead of hitting the Hub's local desktop.
    let pair_body = serde_json::to_vec(&serde_json::json!({
        "token": token,
        "name": "WIN11-WORKSTATION",
        "os": "windows",
        "arch": "x86_64",
        "driver": "windows",
        "pubkey_hex": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "x25519_pubkey_hex": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
    }))
    .unwrap();
    let (st_pair, _, pair_bytes) = http_req(addr, "POST", "/api/desktop/pair", &pair_body);
    assert_eq!(st_pair, 201);
    let paired_v: Value = serde_json::from_slice(&pair_bytes).unwrap();
    let paired_id = paired_v["node"]["id"].as_str().unwrap().to_string();
    assert_eq!(
        paired_v["node"]["pubkey_hex"].as_str(),
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    );
    assert_eq!(
        paired_v["node"]["x25519_pubkey_hex"].as_str(),
        Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
    );

    let (st_nodes, _, nodes_bytes) = http_req(addr, "GET", "/api/management/nodes", b"");
    assert_eq!(st_nodes, 200);
    let nodes_v: Value = serde_json::from_slice(&nodes_bytes).unwrap();
    let found = nodes_v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"].as_str() == Some(paired_id.as_str()))
        .expect("paired node missing from /api/management/nodes");
    assert_eq!(found["status"].as_str(), Some("offline"));

    let (st_act, _, act_bytes) = http_req(
        addr,
        "POST",
        &format!("/api/management/nodes/{paired_id}/action"),
        br#"{"action":"screenshot"}"#,
    );
    assert_eq!(st_act, 503);
    assert!(String::from_utf8_lossy(&act_bytes).contains("offline"));

    std::env::remove_var("ERGON_MODE");
}
