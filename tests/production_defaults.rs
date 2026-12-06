//! A fresh production install (container / VPS behind a reverse proxy) must come up with
//! real per-person sign-in, no way to run unauthenticated, and a first-run Admin setup that
//! a stranger who merely reaches the URL cannot take over.
//!
//! These tests start the real `ergon` binary so process-wide environment settings cannot
//! leak between tests.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);
const PUBLIC_HOST: &str = "ergon.prod.test";

struct Hub {
    child: Child,
    addr: SocketAddr,
    data: PathBuf,
}

impl Drop for Hub {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(self.data.parent().unwrap());
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// `bind` is the --host value; `env` extra environment for the hub.
fn start_hub(bind: &str, env: &[(&str, &str)]) -> Hub {
    let base = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let root = base.join("test-data").join(format!(
        "prod-defaults-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let port = free_port();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_ergon"));
    cmd.args(["--host", bind, "--port", &port.to_string()])
        .env("ERGON_DATA_DIR", &data)
        .env("ERGON_NO_OPEN", "1")
        .env("ERGON_DISABLE_HOST_APP_SCAN", "1")
        .env_remove("ERGON_AUTH_REQUIRED")
        .env_remove("ERGON_ADMIN_USER")
        .env_remove("ERGON_ADMIN_PASSWORD")
        .env_remove("ERGON_SETUP_CODE")
        .env_remove("ERGON_GATE_TOKEN")
        .env_remove("ERGON_TRUST_PROXY")
        .env_remove("ERGON_PUBLIC_URL")
        .env_remove("SERVICE_URL_ERGON")
        .env_remove("ERGON_ALLOWED_HOSTS")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in env {
        cmd.env(k, v);
    }
    let child = cmd.spawn().expect("spawn ergon");
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
    let hub = Hub { child, addr, data };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) {
            let _ = s.write_all(
                b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
            );
            let mut raw = Vec::new();
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = s.read_to_end(&mut raw);
            if raw.starts_with(b"HTTP/1.1 200") {
                break;
            }
        }
        assert!(Instant::now() < deadline, "hub did not start");
        std::thread::sleep(Duration::from_millis(50));
    }
    hub
}

struct Resp {
    status: u16,
    head: String,
    body: String,
    json: Value,
}

fn req(hub: &Hub, method: &str, path: &str, body: &str, headers: &[(&str, &str)]) -> Resp {
    let mut s = TcpStream::connect(hub.addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let mut head = format!("{method} {path} HTTP/1.1\r\n");
    if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
        head.push_str(&format!("Host: 127.0.0.1:{}\r\n", hub.addr.port()));
    }
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    if !body.is_empty() {
        head.push_str("Content-Type: application/json\r\n");
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let sep = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header separator");
    let head = String::from_utf8_lossy(&raw[..sep]).to_string();
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    let body = String::from_utf8_lossy(&raw[sep + 4..]).to_string();
    Resp {
        status,
        head,
        json: serde_json::from_str(&body).unwrap_or(Value::Null),
        body,
    }
}

/// What the reverse proxy (Coolify's Traefik) adds for a visitor on the internet.
const OUTSIDER: &[(&str, &str)] = &[
    ("Host", PUBLIC_HOST),
    ("X-Forwarded-Proto", "https"),
    ("X-Forwarded-For", "203.0.113.9"),
    ("Origin", "https://ergon.prod.test"),
];

fn proxy_env() -> Vec<(&'static str, &'static str)> {
    vec![
        ("ERGON_TRUST_PROXY", "1"),
        ("ERGON_PUBLIC_URL", "https://ergon.prod.test"),
        ("ERGON_ALLOWED_HOSTS", PUBLIC_HOST),
    ]
}

#[test]
fn proxied_hub_enforces_accounts_even_when_it_listens_on_loopback() {
    // A host-level proxy in front of a loopback listener used to run with auth OFF.
    let hub = start_hub("127.0.0.1", &proxy_env());
    let me = req(&hub, "GET", "/api/auth/me", "", OUTSIDER);
    assert_eq!(me.status, 200, "{}", me.head);
    assert_eq!(me.json["auth_required"], json!(true), "{}", me.json);
    assert_eq!(me.json["needs_setup"], json!(true));
    assert_eq!(me.json["setup_code_required"], json!(true));
    for path in [
        "/api/files",
        "/api/threads/main",
        "/api/auth/users",
        "/api/backups",
    ] {
        let r = req(&hub, "GET", path, "", OUTSIDER);
        assert_eq!(r.status, 401, "{path} must require sign-in: {}", r.json);
    }
}

#[test]
fn manager_hub_serves_employee_sign_in_without_opening_management_console() {
    let mut env = proxy_env();
    env.push(("ERGON_MODE", "manager"));
    let hub = start_hub("127.0.0.1", &env);
    let home = req(&hub, "GET", "/", "", OUTSIDER);
    assert_eq!(home.status, 200, "employee sign-in must load: {}", home.body);
    let manage = req(&hub, "GET", "/manage", "", OUTSIDER);
    assert_eq!(manage.status, 403, "management must remain restricted");
    let private = req(&hub, "GET", "/api/files", "", OUTSIDER);
    assert_eq!(private.status, 401, "employee data requires sign-in");
}

#[test]
fn container_bind_enforces_accounts_with_no_proxy_settings_at_all() {
    let hub = start_hub("0.0.0.0", &[]);
    let r = req(&hub, "GET", "/api/files", "", &[]);
    assert_eq!(
        r.status, 401,
        "0.0.0.0 bind must never run with auth off: {}",
        r.json
    );
    let me = req(&hub, "GET", "/api/auth/me", "", &[]);
    assert_eq!(me.json["auth_required"], json!(true));
}

#[test]
fn first_run_admin_setup_needs_the_server_side_code_for_outsiders() {
    let hub = start_hub("127.0.0.1", &proxy_env());
    let setup = |extra: Option<&str>, who: &[(&str, &str)]| {
        let mut b = json!({"username": "boss", "password": "A-long-strong-pass-123!", "display_name": "Boss"});
        if let Some(c) = extra {
            b["setup_code"] = json!(c);
        }
        req(&hub, "POST", "/api/auth/setup", &b.to_string(), who)
    };
    assert_eq!(setup(None, OUTSIDER).status, 403, "no code");
    assert_eq!(
        setup(Some("0000-0000-0000-0000-0000"), OUTSIDER).status,
        403,
        "wrong code"
    );
    let code = std::fs::read_to_string(hub.data.join("setup-code.txt"))
        .expect("setup code file written for the operator")
        .trim()
        .to_string();
    assert!(code.len() >= 20, "{code}");
    let ok = setup(Some(&code), OUTSIDER);
    assert_eq!(ok.status, 201, "{}", ok.json);
    assert!(
        !hub.data.join("setup-code.txt").exists(),
        "code is single-use"
    );
    assert_eq!(
        setup(Some(&code), OUTSIDER).status,
        403,
        "setup only ever works once"
    );
    // The real account flow works end to end: admin token -> employee account -> employee login.
    let token = ok.json["token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {token}");
    let mut hdrs: Vec<(&str, &str)> = OUTSIDER.to_vec();
    hdrs.push(("Authorization", &auth));
    let emp = req(
        &hub,
        "POST",
        "/api/auth/users",
        &json!({"username": "janis", "password": "Another-strong-pass-9!", "role": "member", "display_name": "Janis"}).to_string(),
        &hdrs,
    );
    assert_eq!(emp.status, 201, "{}", emp.json);
    let login = req(
        &hub,
        "POST",
        "/api/auth/login",
        &json!({"username": "janis", "password": "Another-strong-pass-9!"}).to_string(),
        OUTSIDER,
    );
    assert_eq!(login.status, 200, "{}", login.json);
}

#[test]
fn someone_at_the_machine_does_not_need_the_code() {
    // Loopback client addressing the box as localhost: the person sitting at it.
    let hub = start_hub("127.0.0.1", &proxy_env());
    let local: &[(&str, &str)] = &[("Host", "localhost")];
    let me = req(&hub, "GET", "/api/auth/me", "", local);
    assert_eq!(me.json["setup_code_required"], json!(false), "{}", me.json);
    // A same-host proxy also connects from loopback, but it asks for the public name.
    let proxied: &[(&str, &str)] = &[("Host", PUBLIC_HOST), ("Origin", "https://ergon.prod.test")];
    let me = req(&hub, "GET", "/api/auth/me", "", proxied);
    assert_eq!(me.json["setup_code_required"], json!(true), "{}", me.json);
}

#[test]
fn configured_admin_bootstrap_skips_the_open_setup_window_entirely() {
    let mut env = proxy_env();
    env.push(("ERGON_ADMIN_USER", "owner"));
    env.push(("ERGON_ADMIN_PASSWORD", "Bootstrap-pass-123!"));
    let hub = start_hub("127.0.0.1", &env);
    let me = req(&hub, "GET", "/api/auth/me", "", OUTSIDER);
    assert_eq!(me.json["needs_setup"], json!(false), "{}", me.json);
    assert_eq!(me.json["setup_code_required"], json!(false));
    let r = req(
        &hub,
        "POST",
        "/api/auth/setup",
        &json!({"username": "evil", "password": "Evil-pass-12345!"}).to_string(),
        OUTSIDER,
    );
    assert_eq!(r.status, 403);
    assert!(!hub.data.join("setup-code.txt").exists());
}

/// The machine's own non-loopback address (a Docker proxy talks to the hub from one like it).
fn own_private_ip() -> Option<std::net::Ipv4Addr> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4)
            if !v4.is_loopback() && (v4.is_private() || v4.octets()[0] == 100) =>
        {
            Some(v4)
        }
        _ => None,
    }
}

/// Management console behind a reverse proxy that is NOT on this machine (Coolify/Traefik is another
/// container): reachable only for forwarded client addresses the operator listed.
#[test]
fn management_console_behind_a_remote_proxy_honours_the_allow_list_and_ignores_spoofed_loopback() {
    let Some(my_ip) = own_private_ip() else {
        eprintln!("skipped: no private non-loopback address on this machine");
        return;
    };
    let probe = |allow: Option<&str>, xff: &str| -> u16 {
        let mut env = proxy_env();
        env.push(("ERGON_MODE", "manager"));
        if let Some(a) = allow {
            env.push(("ERGON_MGMT_ALLOW_IPS", a));
        }
        let hub = start_hub("0.0.0.0", &env);
        // Reach the hub from our own non-loopback address, as the proxy container would.
        let addr = SocketAddr::new(std::net::IpAddr::V4(my_ip), hub.addr.port());
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let head = format!(
            "GET /manage HTTP/1.1\r\nHost: {PUBLIC_HOST}\r\nX-Forwarded-Proto: https\r\nX-Forwarded-For: {xff}\r\nConnection: close\r\n\r\n"
        );
        s.write_all(head.as_bytes()).unwrap();
        let mut raw = Vec::new();
        let _ = s.read_to_end(&mut raw);
        String::from_utf8_lossy(&raw)
            .split_whitespace()
            .nth(1)
            .and_then(|x| x.parse().ok())
            .unwrap_or(0)
    };
    assert_eq!(
        probe(None, "203.0.113.9"),
        403,
        "no allow-list: outsiders never see the console"
    );
    assert_eq!(
        probe(None, "127.0.0.1"),
        403,
        "a forwarded 127.0.0.1 is not 'local'"
    );
    assert_eq!(
        probe(Some("203.0.113.0/24"), "127.0.0.1"),
        403,
        "spoofed loopback stays refused even with a list"
    );
    assert_ne!(
        probe(Some("203.0.113.0/24"), "203.0.113.9"),
        403,
        "listed office address may open it"
    );
    assert_eq!(
        probe(Some("203.0.113.0/24"), "198.51.100.7"),
        403,
        "unlisted address refused"
    );
    assert_ne!(
        probe(Some("*"), "198.51.100.7"),
        403,
        "explicit wildcard opens the sign-in page"
    );
}

#[test]
fn scan_mode_removes_decoys_and_page_breadcrumb_for_an_authorised_scan() {
    let normal = start_hub("127.0.0.1", &proxy_env());
    let page = req(&normal, "GET", "/", "", OUTSIDER);
    assert!(
        page.body.contains("ergon maintenance console"),
        "normal mode plants the tripwire breadcrumb in the page"
    );
    let probe = req(&normal, "GET", "/.env", "", OUTSIDER);
    assert_eq!(probe.status, 200, "normal mode answers dotenv probes with a decoy");
    let mut env = proxy_env();
    env.push(("ERGON_SCAN_MODE", "1"));
    let scan = start_hub("127.0.0.1", &env);
    let page = req(&scan, "GET", "/", "", OUTSIDER);
    assert_eq!(page.status, 200);
    assert!(
        !page.body.contains("ergon maintenance console") && !page.body.contains("sk-ergon-"),
        "scan mode: no fake key in the page source"
    );
    let r = req(&scan, "GET", "/.env", "", OUTSIDER);
    assert_ne!(r.status, 200, "scan mode: the dotenv path is not a decoy");
    // A scanner hammering probe paths is not banned in scan mode.
    for p in ["/.git/config", "/wp-login.php", "/admin", "/phpinfo.php", "/server-status"] {
        for _ in 0..8 {
            req(&scan, "GET", p, "", OUTSIDER);
        }
    }
    assert_eq!(
        req(&scan, "GET", "/api/health", "", OUTSIDER).status,
        200,
        "scanner not banned"
    );
}

#[test]
fn management_pairing_code_belongs_to_the_selected_employee() {
    let hub = start_hub("127.0.0.1", &[("ERGON_MODE", "manager"), ("ERGON_AUTH_REQUIRED", "1"), ("ERGON_ADMIN_USER", "boss"), ("ERGON_ADMIN_PASSWORD", "Boss-password-12345")]);
    let login = req(&hub, "POST", "/api/auth/login", &json!({"username":"boss","password":"Boss-password-12345"}).to_string(), &[]);
    assert_eq!(login.status, 200, "{}", login.body);
    let bearer = format!("Bearer {}", login.json["token"].as_str().unwrap());
    let headers = [("Authorization", bearer.as_str())];
    let user = req(&hub, "POST", "/api/auth/users", &json!({"username":"worker","password":"Worker-password-12345","role":"member","display_name":"Worker"}).to_string(), &headers);
    assert_eq!(user.status, 201, "{}", user.body);
    let owner = user.json["user"]["person_id"].as_str().unwrap();
    let mint = req(&hub, "POST", "/api/management/installer/token", &json!({"owner_person_id":owner}).to_string(), &headers);
    assert_eq!(mint.status, 200, "{}", mint.body);
    let token = mint.json["token"].as_str().unwrap();
    let pair = req(&hub, "POST", "/api/desktop/pair", &json!({"token":token,"name":"Worker PC","os":"windows","arch":"x86_64"}).to_string(), &[]);
    assert_eq!(pair.status, 201, "{}", pair.body);
    assert_eq!(pair.json["node"]["owner_person_id"], owner);
    let invalid = req(&hub, "POST", "/api/management/installer/token", &json!({"owner_person_id":"not-an-account"}).to_string(), &headers);
    assert_eq!(invalid.status, 400, "{}", invalid.body);
    let user_id = user.json["user"]["id"].as_str().unwrap();
    let disabled = req(&hub, "PATCH", &format!("/api/auth/users/{user_id}"), &json!({"disabled":true}).to_string(), &headers);
    assert_eq!(disabled.status, 200, "{}", disabled.body);
    let mint_disabled = req(&hub, "POST", "/api/management/installer/token", &json!({"owner_person_id":owner}).to_string(), &headers);
    assert_eq!(mint_disabled.status, 400, "{}", mint_disabled.body);
}
