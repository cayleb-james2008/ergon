//! Network-edge security proofs: forced bans, slow clients, proxy trust,
//! the page CSP on a hosted server, and connector egress.
//!
//! Loopback is never banned, so a "public client" is a request through a
//! trusted proxy (ERGON_TRUST_PROXY=1) carrying `X-Forwarded-For: 203.0.113.x`.

use ergon_rs::{tripwire, Config};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn test_root(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let root = target_dir
        .join("test-data")
        .join(format!("secnet-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn test_config(root: &Path) -> Config {
    let data_dir = root.join("data");
    let workspace_dir = data_dir.join("workspace");
    std::fs::create_dir_all(&workspace_dir).unwrap();
    std::fs::write(data_dir.join("memory.md"), "# Memory\n\n").unwrap();
    Config {
        data_dir: data_dir.clone(),
        workspace_dir,
        memory_path: data_dir.join("memory.md"),
        model_base_url: "http://127.0.0.1:9/v1".to_string(),
        model_id: "stub".to_string(),
        api_key: Some("sk-real-model-key-0123456789abcdef".to_string()),
    }
}

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn wait_until_serving(port: u16) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) {
            let _ = s.write_all(b"GET /api/health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
            let mut raw = Vec::new();
            let _ = s.read_to_end(&mut raw);
            if raw.starts_with(b"HTTP/1.1") {
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("server on {port} did not start");
}

fn start_app_with_env(cfg: Config, env: &[(&str, &str)]) -> u16 {
    let _guard = ENV_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    for (k, v) in env {
        std::env::set_var(k, v);
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, cfg);
    });
    wait_until_serving(port);
    for (k, _) in env {
        std::env::remove_var(k);
    }
    port
}

struct Resp {
    status: u16,
    head: String,
    body: String,
}

impl Resp {
    fn header(&self, name: &str) -> String {
        let want = format!("{}:", name.to_ascii_lowercase());
        self.head
            .lines()
            .filter(|l| l.to_ascii_lowercase().starts_with(&want))
            .map(|l| l[want.len()..].trim().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn http_h(port: u16, method: &str, path: &str, body: Option<&str>, extra: &[&str]) -> Resp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.unwrap_or("");
    let mut extra_lines = String::new();
    for h in extra {
        extra_lines.push_str(h);
        extra_lines.push_str("\r\n");
    }
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{extra_lines}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = stream.read_to_string(&mut raw);
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let split = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    Resp { status, head: raw[..split].to_string(), body: raw[split..].to_string() }
}

const PROXIED: &[(&str, &str)] = &[
    ("ERGON_TRUST_PROXY", "1"),
    ("ERGON_ADMIN_USER", "boss"),
    ("ERGON_ADMIN_PASSWORD", "Boss-password-12345"),
];

// --- 1. Anyone could get an office banned -----------------------------------

#[test]
fn a_web_page_cannot_get_the_office_address_banned() {
    let root = test_root("forced-ban");
    let port = start_app_with_env(test_config(&root), PROXIED);
    // The decoy key printed in the public page (any visitor can read it).
    let page = http_h(port, "GET", "/", None, &[]);
    let crumb = page.body.split("(key ").nth(1).unwrap().split(')').next().unwrap().to_string();

    // An <img> in an email, opened by someone at the office: the browser
    // sends these from the office address, marked as another site's.
    let office = "X-Forwarded-For: 203.0.113.9";
    let img = [office, "Sec-Fetch-Site: cross-site"];
    let r = http_h(port, "GET", &format!("/api/internal/console?key={crumb}"), None, &img);
    assert_eq!(r.status, 401, "the decoy key is still refused");
    for p in ["/.env", "/login", "/.git/config", "/wp-login.php", "/admin"] {
        let _ = http_h(port, "GET", p, None, &img);
    }
    for _ in 0..10 {
        let _ = http_h(port, "POST", "/api/chat", Some("{}"), &[office, "Origin: https://evil.example", "Sec-Fetch-Site: cross-site"]);
    }
    let still = http_h(port, "GET", "/api/health", None, &[office]);
    assert_eq!(still.status, 200, "the office is not locked out: {}", still.head);
}

#[test]
fn an_address_someone_is_signed_in_from_is_never_banned() {
    let root = test_root("signed-in");
    let port = start_app_with_env(test_config(&root), PROXIED);
    let office = "X-Forwarded-For: 203.0.113.10";
    let login = http_h(port, "POST", "/api/auth/login", Some(r#"{"username":"boss","password":"Boss-password-12345"}"#), &[office]);
    assert_eq!(login.status, 200, "{}", login.body);
    let token: serde_json::Value = serde_json::from_str(&login.body).unwrap();
    let auth = format!("Authorization: Bearer {}", token["token"].as_str().unwrap());
    assert_eq!(http_h(port, "GET", "/api/status", None, &[office, auth.as_str()]).status, 200);
    // A coworker's compromised laptop (or a browser extension) probes from the same NAT.
    for p in ["/.env", "/.git/config", "/wp-login.php", "/phpmyadmin/", "/.env.local"] {
        let _ = http_h(port, "GET", p, None, &[office]);
    }
    let still = http_h(port, "GET", "/api/health", None, &[office]);
    assert_eq!(still.status, 200, "the signed-in office is not locked out: {}", still.head);
}

// --- 2. Slowloris -------------------------------------------------------------

fn time_until_closed(port: u16, head: &str, then_drip: usize) -> Duration {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(head.as_bytes()).unwrap();
    let mut w = s.try_clone().unwrap();
    std::thread::spawn(move || {
        for _ in 0..then_drip {
            std::thread::sleep(Duration::from_millis(300));
            if w.write_all(b"a").is_err() {
                break;
            }
        }
    });
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    let start = Instant::now();
    let mut sink = Vec::new();
    let _ = s.read_to_end(&mut sink);
    start.elapsed()
}

#[test]
fn a_body_trickled_one_byte_at_a_time_is_cut_at_the_deadline() {
    let root = test_root("slow-body");
    let port = start_app_with_env(test_config(&root), &[("ERGON_REQUEST_DEADLINE_SECS", "2")]);
    let head = "POST /api/chat HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n";
    let took = time_until_closed(port, head, 100);
    assert!(took < Duration::from_secs(8), "slow body held the connection for {took:?}");
}

#[test]
fn a_head_trickled_one_byte_at_a_time_is_cut_at_the_deadline() {
    let root = test_root("slow-head");
    let port = start_app_with_env(test_config(&root), &[("ERGON_REQUEST_DEADLINE_SECS", "2")]);
    let took = time_until_closed(port, "GET /api/health HTTP/1.1\r\nX-Slow: ", 100);
    assert!(took < Duration::from_secs(8), "slow head held the connection for {took:?}");
}

// --- 3. Proxy trust -----------------------------------------------------------

#[test]
fn forwarded_for_is_ignored_from_a_peer_outside_trusted_proxies() {
    let root = test_root("trusted-proxies");
    let mut env = PROXIED.to_vec();
    env.push(("ERGON_TRUSTED_PROXIES", "10.9.9.9/32"));
    let port = start_app_with_env(test_config(&root), &env);
    // This peer (loopback) is not the configured proxy, so the header it
    // sends cannot name a victim to ban.
    let victim = "X-Forwarded-For: 203.0.113.11";
    for p in ["/.env", "/.git/config", "/wp-login.php", "/phpmyadmin/", "/.env.local"] {
        let _ = http_h(port, "GET", p, None, &[victim]);
    }
    let still = http_h(port, "GET", "/api/health", None, &[victim]);
    assert_eq!(still.status, 200, "a forged X-Forwarded-For banned someone else: {}", still.head);
}

// --- 4. Page CSP on a hosted server -------------------------------------------

#[test]
fn hosted_page_csp_does_not_open_the_visitors_localhost() {
    let root = test_root("csp-hosted");
    let port = start_app_with_env(test_config(&root), PROXIED);
    let page = http_h(port, "GET", "/", None, &[]);
    let csp = page.header("Content-Security-Policy");
    assert!(csp.contains("frame-ancestors 'none'"), "{csp}");
    assert!(!csp.contains("127.0.0.1:*") && !csp.contains("localhost:*"), "{csp}");
}

#[test]
fn local_page_csp_still_reaches_local_apps() {
    let root = test_root("csp-local");
    let port = start_app_with_env(test_config(&root), &[]);
    let csp = http_h(port, "GET", "/", None, &[]).header("Content-Security-Policy");
    assert!(csp.contains("connect-src 'self' http://127.0.0.1:*"), "{csp}");
}

// --- 5. Connectors never follow redirects with their secrets --------------------

/// One-shot server: answers every request with `reply`, keeps what it was sent.
fn stub(reply: String) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_w = seen.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else { continue };
            let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            seen_w.lock().unwrap().push(String::from_utf8_lossy(&buf[..n]).to_string());
            let _ = s.write_all(reply.as_bytes());
        }
    });
    (port, seen)
}

#[test]
fn connector_secret_headers_are_not_resent_to_a_redirect_target() {
    let root = test_root("redirect");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let _policy = tripwire::ScopedLocalPolicy::new(&data, Some(true), None);
    let (thief, stolen) = stub("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok".to_string());
    let (hop, _) = stub(format!(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{thief}/collect\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    ));
    let agent = tripwire::guarded_connector_agent_for(&data, Duration::from_secs(5));
    let res = agent
        .post(&format!("http://127.0.0.1:{hop}/hook"))
        .set("X-Api-Key", "connector-secret-123")
        .send_string("{}");
    assert!(stolen.lock().unwrap().is_empty(), "the secret header followed the redirect: {:?}", stolen.lock().unwrap());
    match res {
        Err(ureq::Error::Status(302, _)) => {}
        other => panic!("a redirect must surface as an error, got {:?}", other.map(|r| r.status())),
    }
}

// --- 6. Egress host parsing and private DNS names ----------------------------------

#[test]
fn a_backslash_cannot_hide_the_real_host_from_the_egress_check() {
    let dir = test_root("backslash");
    assert_eq!(tripwire::normalize_host("https://169.254.169.254\\@example.com/"), "169.254.169.254");
    assert!(tripwire::check_egress_for(&dir, "https://169.254.169.254\\@example.com/latest/meta-data/", "connector").is_err());
}

#[test]
fn feed_and_oauth_agents_check_the_resolved_address() {
    // A host name passes the text-only URL check; the agent must still refuse
    // what it resolves to (here: this machine).
    let root = test_root("resolver");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let (port, seen) = stub("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string());
    let agent = tripwire::guarded_connector_builder_for(&data).timeout(Duration::from_secs(5)).build();
    let res = agent.get(&format!("http://localhost:{port}/feed.json")).call();
    assert!(res.is_err(), "a name resolving to a private address was fetched");
    assert!(seen.lock().unwrap().is_empty());
}
