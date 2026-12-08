//! The company files library: one shared drive every agent and person can use, with role-limited files.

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
            "shared-files-{}-{}-{label}",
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
fn the_company_drive_is_shared_by_agents_and_people_with_role_limits_and_undo() {
    let env = TestEnv::new("drive");
    let addr = spawn_server(env.cfg.clone());
    let (admin, pm, inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let agent = |cookie: &str| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, cookie) };
        let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
        move |args: Value| execute_tool_full(&cfg, &ctx, "company_files", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap())
    };
    let (admin_agent, pm_agent, inst_agent) = (agent(&admin), agent(&pm), agent(&inst));

    // The PM's agent files a price list for everyone and a margin sheet for office roles only.
    pm_agent(json!({ "action": "write", "path": "pricing/2026/bleacher-prices.txt", "content": "Bleacher 10-row: 4,200", "roles": "everyone" })).unwrap();
    pm_agent(json!({ "action": "write", "path": "finance/margins.txt", "content": "margin 31%", "roles": ["pm", "office"] })).unwrap();

    // The installer's agent sees the price list and reads it, but the margin sheet isn't there for them.
    let seen = inst_agent(json!({ "action": "list" })).unwrap();
    assert_eq!(seen["files"].as_array().unwrap().len(), 1, "{seen}");
    assert!(inst_agent(json!({ "action": "read", "path": "pricing/2026/bleacher-prices.txt" })).unwrap()["text"].as_str().unwrap().contains("4,200"));
    assert!(inst_agent(json!({ "action": "read", "path": "finance/margins.txt" })).is_err());
    assert!(inst_agent(json!({ "action": "write", "path": "finance/margins.txt", "content": "x" })).unwrap_err().contains("can't see"));
    assert_eq!(http_req(addr, "GET", "/api/company/files/content?path=finance/margins.txt", None, Some(&inst)).status, 404);
    // ...but an admin sees both, and people on the Library screen see the same list as agents.
    assert_eq!(http_req(addr, "GET", "/api/company/files", None, Some(&admin)).json()["files"].as_array().unwrap().len(), 2);
    assert_eq!(http_req(addr, "GET", "/api/company/files?q=bleacher", None, Some(&inst)).json()["files"].as_array().unwrap().len(), 1);

    // Anyone who can see a file may update it; the old copy is kept, and only the saver or an admin may change who sees it or delete it.
    inst_agent(json!({ "action": "write", "path": "pricing/2026/bleacher-prices.txt", "content": "Bleacher 10-row: 4,350" })).unwrap();
    let versions = env.cfg.data_dir.join("company/files-versions/pricing/2026/bleacher-prices.txt");
    assert_eq!(std::fs::read_dir(versions).unwrap().count(), 1);
    assert!(inst_agent(json!({ "action": "write", "path": "pricing/2026/bleacher-prices.txt", "content": "y", "roles": ["installer"] })).unwrap_err().contains("only the person"));
    assert!(inst_agent(json!({ "action": "delete", "path": "pricing/2026/bleacher-prices.txt" })).unwrap_err().contains("only the person"));

    // A person uploads from the screen, an agent fetches it into its workspace to work with.
    let up = http_req(addr, "POST", "/api/company/files", Some(&json!({ "path": "logos/mark.bin", "content": "AAEC", "encoding": "base64" }).to_string()), Some(&pm));
    assert_eq!(up.status, 201, "{}", up.body);
    let got = inst_agent(json!({ "action": "get", "path": "logos/mark.bin", "as": "mark.bin" })).unwrap();
    assert_eq!(got["copied_to"], "mark.bin");
    assert_eq!(std::fs::read(find_person_cfg(&env.cfg, &person_id_for(addr, &inst)).workspace_dir.join("mark.bin")).unwrap(), vec![0, 1, 2]);
    let dl = http_req(addr, "GET", "/api/company/files/content?path=logos/mark.bin&download=1", None, Some(&inst));
    assert_eq!(dl.status, 200);

    // Names that climb out of the drive are refused everywhere.
    for bad in ["../secrets", "/etc/passwd", "a/../b", ".hidden/x", "c:/x", "a//b"] {
        assert!(admin_agent(json!({ "action": "write", "path": bad, "content": "x" })).is_err(), "{bad}");
    }
    assert_eq!(http_req(addr, "POST", "/api/company/files", Some(&json!({ "path": "../x", "content": "x" }).to_string()), Some(&admin)).status, 400);

    // Deleting takes it off the shelf but keeps the last copy.
    assert_eq!(http_req(addr, "DELETE", "/api/company/files?path=logos/mark.bin", None, Some(&inst)).status, 403);
    assert_eq!(http_req(addr, "DELETE", "/api/company/files?path=logos/mark.bin", None, Some(&admin)).status, 200);
    assert_eq!(http_req(addr, "GET", "/api/company/files/content?path=logos/mark.bin", None, Some(&admin)).status, 404);
    assert!(env.cfg.data_dir.join("company/files-versions/logos/mark.bin").exists());

    // Every file is also filed under a category by itself; a person can pick another, and made-up ones are refused.
    let pick = |who: &str, body: Value| http_req(addr, "POST", "/api/company/files/category", Some(&body.to_string()), Some(who));
    let picked = pick(&pm, json!({ "path": "pricing/2026/bleacher-prices.txt", "category": "products" }));
    assert_eq!((picked.status, picked.json()["category"].clone()), (200, json!("Products & prices")), "{}", picked.body);
    let listed = http_req(addr, "GET", "/api/company/files?category=products", None, Some(&inst)).json();
    assert_eq!(listed["files"].as_array().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["categories"].as_array().unwrap().len(), 12);
    assert_eq!(pick(&pm, json!({ "path": "pricing/2026/bleacher-prices.txt", "category": "Spaceships" })).status, 400);
    assert_eq!(pick(&inst, json!({ "path": "finance/margins.txt", "category": "Other" })).status, 404, "a file you cannot see cannot be filed by you");

    // A deleted file can be put back (one click on the screen, or one sentence to an agent) for the person who saved it and for admins.
    let removed_for = |who: &str| http_req(addr, "GET", "/api/company/files", None, Some(who)).json()["removed"].as_array().cloned().unwrap_or_default();
    assert!(removed_for(&admin).iter().any(|r| r["path"] == "logos/mark.bin"));
    assert!(removed_for(&pm).iter().any(|r| r["path"] == "logos/mark.bin"), "the person who saved it can put it back");
    assert!(removed_for(&inst).is_empty(), "someone who did not save it cannot");
    let restore = |who: &str, path: &str| http_req(addr, "POST", "/api/company/files/restore", Some(&json!({ "path": path }).to_string()), Some(who));
    assert_eq!(restore(&inst, "logos/mark.bin").status, 404);
    let back = restore(&pm, "logos/mark.bin");
    assert_eq!(back.status, 200, "{}", back.body);
    assert_eq!(back.json()["author"], json!(person_id_for(addr, &pm)), "it comes back as it was, with its saver");
    let dl = http_req(addr, "GET", "/api/company/files/content?path=logos/mark.bin&download=1", None, Some(&inst));
    assert_eq!((dl.status, dl.body.len() > 0), (200, true));
    assert_eq!(restore(&pm, "logos/mark.bin").status, 404, "nothing is left to put back");
    assert!(removed_for(&admin).is_empty());

    // The agent can do it too, and a name used in the meantime is never overwritten.
    let said = admin_agent(json!({ "action": "delete", "path": "logos/mark.bin" })).unwrap();
    assert_eq!(said["can_restore_for_30_days"], true);
    admin_agent(json!({ "action": "write", "path": "logos/mark.bin", "content": "new logo" })).unwrap();
    assert_eq!(admin_agent(json!({ "action": "list", "category": "removed" })).unwrap()["recently_removed_files"][0]["path"], "logos/mark.bin");
    let back = admin_agent(json!({ "action": "restore", "path": "logos/mark.bin" })).unwrap();
    assert_eq!(back["restored"]["path"], "logos/mark (restored).bin");
    assert_eq!(std::fs::read(env.cfg.data_dir.join("company/files/logos/mark (restored).bin")).unwrap(), vec![0, 1, 2]);
    assert_eq!(std::fs::read(env.cfg.data_dir.join("company/files/logos/mark.bin")).unwrap(), b"new logo");
    assert!(admin_agent(json!({ "action": "restore", "path": "logos/mark.bin" })).unwrap_err().contains("nothing removed"));
}

#[test]
fn a_new_file_the_agent_saves_stays_private_until_its_person_says_who_sees_it() {
    let env = TestEnv::new("drive-private");
    let addr = spawn_server(env.cfg.clone());
    let (admin, pm, inst) = setup_multi_user(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let agent = |cookie: &str| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: person_id_for(addr, cookie) };
        let cfg = find_person_cfg(&env.cfg, &ctx.person_id);
        move |args: Value| execute_tool_full(&cfg, &ctx, "company_files", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap())
    };
    let (admin_agent, pm_agent, inst_agent) = (agent(&admin), agent(&pm), agent(&inst));
    let seen_by = |who: &dyn Fn(Value) -> Result<Value, String>| who(json!({ "action": "list" })).unwrap()["files"].as_array().unwrap().len();

    // The installer brings a supplier sheet and the agent files it without being told who sees it: only the saver and admins do,
    // and the answer tells the agent to ask the person.
    let saved = inst_agent(json!({ "action": "write", "path": "suppliers/prices.csv", "content": "supplier,price\nAcme,4" })).unwrap();
    assert!(saved["visible_to"].as_str().unwrap().starts_with("only admin"), "{saved}");
    assert!(saved["next"].as_str().unwrap().contains("request_checkpoint") && saved["next"].as_str().unwrap().contains("share"), "{saved}");
    assert_eq!((seen_by(&inst_agent), seen_by(&admin_agent), seen_by(&pm_agent)), (1, 1, 0), "the saver and admins see it, the PM does not");
    assert_eq!(http_req(addr, "GET", "/api/company/files/content?path=suppliers/prices.csv", None, Some(&pm)).status, 404);

    // Only the saver or an admin chooses who sees it; a colleague who cannot see it cannot.
    assert!(pm_agent(json!({ "action": "share", "path": "suppliers/prices.csv", "roles": "everyone" })).is_err());
    assert!(inst_agent(json!({ "action": "share", "path": "suppliers/prices.csv" })).unwrap_err().contains("needs args.roles"));
    inst_agent(json!({ "action": "share", "path": "suppliers/prices.csv", "roles": ["office", "pm"] })).unwrap();
    assert_eq!((seen_by(&pm_agent), seen_by(&inst_agent)), (1, 1), "now the PM sees it, and the saver still does");
    inst_agent(json!({ "action": "share", "path": "suppliers/prices.csv", "roles": "everyone" })).unwrap();
    assert_eq!(http_req(addr, "GET", "/api/company/files", None, Some(&pm)).json()["files"][0]["roles"], json!([]));

    // A file saved over keeps who sees it; naming the audience up front asks nothing; a wrong format never opens a file to everyone.
    let again = pm_agent(json!({ "action": "write", "path": "suppliers/prices.csv", "content": "supplier,price\nAcme,5" })).unwrap();
    assert!(again.get("next").is_none() && again["visible_to"] == "everyone", "{again}");
    let named = pm_agent(json!({ "action": "write", "path": "finance/margins.txt", "content": "m", "roles": "office" })).unwrap();
    assert_eq!(named["saved"]["roles"], json!(["office"]), "{named}");
    assert!(named.get("next").is_none() && named["visible_to"].as_str().unwrap().starts_with("only office"), "{named}");
    for bad in [json!(5), json!(["offcie"]), json!("offcie")] {
        let err = pm_agent(json!({ "action": "write", "path": "finance/other.txt", "content": "m", "roles": bad })).unwrap_err();
        assert!(err.contains("roles") || err.contains("unknown role"), "{bad}: {err}");
    }
    assert_eq!(seen_by(&inst_agent), 1, "nothing leaked by those refusals");
    // The admin, saving a file the same way, also asks.
    assert!(admin_agent(json!({ "action": "write", "path": "notes.txt", "content": "n" })).unwrap().get("next").is_some());
    // Every role named is the same as everyone, and it reads as one plain setting.
    let all = inst_agent(json!({ "action": "share", "path": "suppliers/prices.csv", "roles": ["admin", "pm", "ae", "office", "installer", "member"] })).unwrap();
    assert_eq!((all["visible_to"].as_str().unwrap(), &all["shared"]["roles"]), ("everyone", &json!([])), "{all}");
}
