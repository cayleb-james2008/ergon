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
            "import-records-{}-{}-{label}",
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

#[test]
fn old_system_data_lands_in_the_shared_database_for_the_right_roles_only() {
    let env = TestEnv::new("import");
    let addr = spawn_server(env.cfg.clone());
    let (admin_cookie, _pm, inst_cookie) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let ctx_for = |cookie: &str| ToolCtx {
        library: lib.clone(),
        root_data_dir: env.cfg.data_dir.clone(),
        person_id: person_id_for(addr, cookie),
    };
    let (admin_ctx, bob_ctx) = (ctx_for(&admin_cookie), ctx_for(&inst_cookie));
    let admin_cfg = find_person_cfg(&env.cfg, &admin_ctx.person_id);
    let bob_cfg = find_person_cfg(&env.cfg, &bob_ctx.person_id);

    // A spreadsheet export from the old accounting system, with a quoted comma.
    std::fs::write(
        admin_cfg.workspace_dir.join("old-invoices.csv"),
        "Invoice,Customer,Total\nA-1,\"Hartford Public Schools, Dist 4\",1200.50\nA-2,Acme Bleachers,87\n",
    )
    .unwrap();
    let run = |cfg: &Config, ctx: &ToolCtx, args: Value| execute_tool_full(cfg, ctx, "import_records", &args);

    let out: Value = serde_json::from_str(&run(&admin_cfg, &admin_ctx, json!({ "source": "Old-Invoices", "file": "old-invoices.csv" })).unwrap()).unwrap();
    assert_eq!(out["rows"], 2);
    // Rows an agent read from some other system (database, app, mail) go in the same way.
    run(&admin_cfg, &admin_ctx, json!({ "source": "crm", "origin": "legacy CRM via MCP",
        "columns": ["Name", "Phone"], "rows": [["Lena Ortiz", "555-0100"], ["Sam", null]] })).unwrap();

    // Anyone allowed can find it, with the company's own wording.
    let q = http_req(addr, "GET", "/api/company/db?table=imported&query=hartford", None, Some(&admin_cookie));
    assert_eq!(q.status, 200, "{}", q.body);
    assert_eq!(q.json()["total"], 1);
    assert!(q.body.contains("Hartford Public Schools, Dist 4") && q.body.contains("old-invoices"));
    let list = http_req(addr, "GET", "/api/company/db?table=imports", None, Some(&admin_cookie)).json();
    assert_eq!(list["total"], 2);
    let summary = http_req(addr, "GET", "/api/company/db?table=summary", None, Some(&admin_cookie)).json();
    assert_eq!(summary["counts"]["imported_rows"], 4);
    // Agents learn the data exists from shared memory, and re-importing replaces it.
    run(&admin_cfg, &admin_ctx, json!({ "source": "crm", "columns": ["Name"], "rows": [["Only One"]] })).unwrap();
    let mem = http_req(addr, "GET", "/api/company/memory", None, Some(&admin_cookie)).body;
    assert_eq!(mem.matches("[import:crm]").count(), 1);
    assert!(mem.contains("1 rows imported"));
    assert!(http_req(addr, "GET", "/api/company/db?table=imported&query=lena", None, Some(&admin_cookie)).body.contains("\"total\":0"));

    // Installers cannot import or read it, and bad input is refused plainly.
    assert!(run(&bob_cfg, &bob_ctx, json!({ "source": "x", "columns": ["a"], "rows": [["1"]] })).unwrap_err().contains("forbidden"));
    assert_eq!(http_req(addr, "GET", "/api/company/db?table=imported", None, Some(&inst_cookie)).status, 403);
    assert!(run(&admin_cfg, &admin_ctx, json!({ "source": "../evil", "file": "old-invoices.csv" })).is_err());
    assert!(run(&admin_cfg, &admin_ctx, json!({ "source": "a", "file": "../../etc/passwd" })).is_err());
    let unsupported = run(&admin_cfg, &admin_ctx, json!({ "source": "a", "file": "old.mdb" })).unwrap_err();
    assert!(unsupported.contains("learn_task"), "{unsupported}");

    // Survives a restart.
    let addr2 = spawn_server(env.cfg.clone());
    let c2 = login(addr2, "alice_admin", "AdminPassword!123");
    assert_eq!(http_req(addr2, "GET", "/api/company/db?table=imported&query=acme", None, Some(&c2)).json()["total"], 1);
}
