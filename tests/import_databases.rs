//! Wave 2 Step 3a Integration Tests: Shared Company DB & Role-Scoped Company Memory.

use ergon_rs::{
    execute_tool_full, library, serve_with_gate, Config, Person, ToolCtx,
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
            "import-databases-{}-{}-{label}",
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

fn setup_multi_user(addr: SocketAddr) -> (String, String, String) {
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
    assert_eq!(setup.status, 201, "setup failed: {}", setup.body);
    let admin_cookie = setup.session_cookie().unwrap();

    for (u, role, name) in [
        ("carol_pm", "pm", "Carol PM"),
        ("bob_inst", "installer", "Bob Installer"),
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

    let pm_cookie = login(addr, "carol_pm", "UserPassword!123");
    let inst_cookie = login(addr, "bob_inst", "UserPassword!123");
    (admin_cookie, pm_cookie, inst_cookie)
}

fn person_id_for(addr: SocketAddr, cookie: &str) -> String {
    let me = http_req(addr, "GET", "/api/auth/me", None, Some(cookie));
    assert_eq!(me.status, 200);
    me.json()["user"]["person_id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn find_person_cfg(root_cfg: &Config, person_id: &str) -> Config {
    if person_id == "default" {
        root_cfg.clone()
    } else {
        root_cfg.person_config(&Person {
            id: person_id.to_string(),
            name: person_id.to_string(),
            role: String::new(),
        })
    }
}

fn save(addr: SocketAddr, cookie: &str, body: Value) -> HttpResp {
    http_req(addr, "POST", "/api/import/sources", Some(&body.to_string()), Some(cookie))
}

fn found(addr: SocketAddr, cookie: &str, query: &str) -> u64 {
    http_req(addr, "GET", &format!("/api/company/db?table=imported&query={query}"), None, Some(cookie)).json()["total"].as_u64().unwrap()
}

/// Every table of a server database comes in, a bad password saves nothing, and writing is refused.
fn prove_server(kind: &str, url: &str, bad_url: &str, jobs_table: &str) {
    let env = TestEnv::new(kind);
    let addr = spawn_server(env.cfg.clone());
    let (admin, _pm, inst) = setup_multi_user(addr);
    let name = format!("old{kind}");
    assert_eq!(save(addr, &inst, json!({ "name": name, "kind": kind, "connection": url })).status, 403);

    let bad = save(addr, &admin, json!({ "name": name, "kind": kind, "connection": bad_url }));
    assert_eq!(bad.status, 400, "{}", bad.body);
    assert!(!bad.body.contains(bad_url) && !bad.body.to_lowercase().contains("wrongpass"), "error must not echo the password: {}", bad.body);
    assert_eq!(http_req(addr, "GET", "/api/import/sources", None, Some(&admin)).json()["sources"].as_array().unwrap().len(), 0);

    let ok = save(addr, &admin, json!({ "name": name, "kind": kind, "connection": url, "every_hours": 24 }));
    assert_eq!(ok.status, 200, "{}", ok.body);
    let done = ok.json();
    let sets: Vec<&str> = done["datasets"].as_array().unwrap().iter().map(|d| d["source"].as_str().unwrap()).collect();
    assert!(sets.contains(&format!("{name}-{jobs_table}").as_str()) && sets.contains(&format!("{name}-notes").as_str()), "{sets:?}");
    assert_eq!(found(addr, &admin, "hartford"), 1);
    assert_eq!(found(addr, &admin, "bleacher%20set"), 1);
    eprintln!("{kind} notes: {}", http_req(addr, "GET", "/api/company/db?table=imported&query=bleacher", None, Some(&admin)).body);
    assert_eq!(found(addr, &admin, "caf%C3%A9"), 1, "unicode survives");
    let hit = http_req(addr, "GET", "/api/company/db?table=imported&query=hartford", None, Some(&admin)).json();
    assert_eq!(hit["rows"][0]["total"], "1200.50");
    assert!(hit["rows"][0]["created"].as_str().unwrap().starts_with("2019-03-04"), "{hit}");
    let notes = http_req(addr, "GET", "/api/company/db?table=imported&query=comma%2C%20and", None, Some(&admin)).json();
    assert_eq!(notes["rows"][0]["text"], "comma, and \"quote\"\nnewline");

    // The password is in the vault, never in the saved list.
    let listed = http_req(addr, "GET", "/api/import/sources", None, Some(&admin)).body;
    assert!(!listed.contains("secretpass") && !listed.contains("//"), "{listed}");

    // A saved query brings in just that.
    let sel = save(addr, &admin, json!({ "name": format!("{name}q"), "kind": kind, "connection": url, "query": "SELECT customer, total FROM jobs ORDER BY total DESC" }));
    assert_eq!(sel.status, 200, "{}", sel.body);
    assert_eq!(sel.json()["rows"], 2);
    // Anything that is not one SELECT is refused, and nothing was changed.
    for bad_q in ["DROP TABLE jobs", "SELECT 1; DELETE FROM jobs", "DELETE FROM jobs"] {
        let r = save(addr, &admin, json!({ "name": format!("{name}w"), "kind": kind, "connection": url, "query": bad_q }));
        assert_eq!(r.status, 400, "{bad_q}: {}", r.body);
    }
    let before = found(addr, &admin, "hartford");
    let again = http_req(addr, "POST", &format!("/api/import/sources/{name}/run"), None, Some(&admin));
    assert_eq!(again.status, 200, "{}", again.body);
    assert_eq!(found(addr, &admin, "hartford"), before, "refreshed in place, not doubled");
}

#[test]
fn sqlite_file_comes_in_whole_and_read_only() {
    let env = TestEnv::new("sqlite");
    let ws = env.cfg.data_dir.join("workspace");
    std::fs::create_dir_all(&ws).unwrap();
    {
        let c = rusqlite::Connection::open(ws.join("old.db")).unwrap();
        c.execute_batch("CREATE TABLE jobs(id INTEGER, customer TEXT, total REAL, logo BLOB); INSERT INTO jobs VALUES (1,'Hartford Schools',1200.5,x'0102'),(2,'Acme',87,NULL); CREATE TABLE \"odd name\"(a TEXT); INSERT INTO \"odd name\" VALUES ('x, y');").unwrap();
    }
    let addr = spawn_server(env.cfg.clone());
    let (admin, _pm, _inst) = setup_multi_user(addr);
    let r = save(addr, &admin, json!({ "name": "legacy", "kind": "sqlite", "file": "old.db" }));
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(r.json()["rows"], 3);
    assert_eq!(found(addr, &admin, "hartford"), 1);
    assert_eq!(found(addr, &admin, "x%2C%20y"), 1);
    assert_eq!(found(addr, &admin, "binary%2C%202%20bytes"), 1);
    assert_eq!(save(addr, &admin, json!({ "name": "w", "kind": "sqlite", "file": "old.db", "query": "DELETE FROM jobs" })).status, 400);
    assert_eq!(save(addr, &admin, json!({ "name": "w", "kind": "sqlite", "file": "../../etc/passwd" })).status, 400);
    assert_eq!(save(addr, &admin, json!({ "name": "w", "kind": "sqlite", "file": "nothere.db" })).status, 400);
}

#[test]
fn postgres_database_comes_in() {
    let Ok(url) = std::env::var("ERGON_TEST_PG_URL") else { return eprintln!("skipped: set ERGON_TEST_PG_URL (scripts/test-import-databases.sh does)") };
    prove_server("postgres", &url, &url.replace("secretpass", "wrongpass"), "jobs");
}

#[test]
fn mysql_database_comes_in() {
    let Ok(url) = std::env::var("ERGON_TEST_MYSQL_URL") else { return eprintln!("skipped: set ERGON_TEST_MYSQL_URL (scripts/test-import-databases.sh does)") };
    prove_server("mysql", &url, &url.replace("secretpass", "wrongpass"), "jobs");
}

#[test]
fn unreachable_servers_and_missing_tools_fail_plainly_and_save_nothing() {
    let env = TestEnv::new("unreachable");
    let addr = spawn_server(env.cfg.clone());
    let (admin, _pm, _inst) = setup_multi_user(addr);
    for (kind, conn) in [("sqlserver", "server=tcp:127.0.0.1,1;user=u;password=hunter2hunter2;database=d"), ("postgres", "postgres://u:hunter2hunter2@127.0.0.1:1/d?sslmode=disable"), ("mysql", "mysql://u:hunter2hunter2@127.0.0.1:1/d")] {
        let r = save(addr, &admin, json!({ "name": "down", "kind": kind, "connection": conn }));
        assert_eq!(r.status, 400, "{kind}: {}", r.body);
        assert!(!r.body.contains("hunter2hunter2"), "{kind} leaked the password: {}", r.body);
    }
    assert_eq!(save(addr, &admin, json!({ "name": "x", "kind": "oracle", "connection": "x" })).status, 400);
    std::fs::create_dir_all(env.cfg.data_dir.join("workspace")).unwrap();
    std::fs::write(env.cfg.data_dir.join("workspace/old.mdb"), b"not really access").unwrap();
    assert_eq!(save(addr, &admin, json!({ "name": "acc", "kind": "access", "file": "old.mdb" })).status, 400);
    assert_eq!(http_req(addr, "GET", "/api/import/sources", None, Some(&admin)).json()["sources"].as_array().unwrap().len(), 0);
}

#[test]
fn sql_server_database_comes_in() {
    let Ok(url) = std::env::var("ERGON_TEST_MSSQL_URL") else { return eprintln!("skipped: set ERGON_TEST_MSSQL_URL (scripts/test-import-databases.sh does when Docker is available)") };
    prove_server("sqlserver", &url, &url.replace("Secretpass", "Wrongpass"), "jobs");
}
