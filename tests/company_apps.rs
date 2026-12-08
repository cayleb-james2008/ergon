//! Company apps over the real server and real sign-ins: who is using an app, its tables with their own scope,
//! notes that land on Today and wake a phone, and a locked frame that gives a page nothing but the kit.

use ergon_rs::library::Library;
use ergon_rs::tools::{execute_tool_full, ToolCtx};
use ergon_rs::{Config, Person};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

struct Reply {
    status: u16,
    head: String,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }
    fn cookie(&self) -> String {
        self.head.lines().filter_map(|l| l.split_once("ergon_session=")).map(|(_, v)| format!("ergon_session={}", v.split(';').next().unwrap())).next().unwrap_or_default()
    }
}

fn http(port: u16, method: &str, path: &str, body: Option<&Value>, cookie: &str) -> Reply {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, text) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    Reply { status: head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0), head: head.to_string(), text: text.to_string() }
}

struct Who {
    person: Person,
    cookie: String,
}

#[test]
fn an_app_knows_who_uses_it_keeps_its_rows_apart_and_tells_people() {
    let root = std::env::temp_dir().join(format!("ergon-company-apps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("data/workspace"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "offline".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let _policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve_with_gate(l, c, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(80));

    let setup = http(port, "POST", "/api/auth/setup", Some(&json!({"username": "admin", "password": "AdminPassword123", "display_name": "Ada Admin", "email": "ada@demo.example"})), "");
    assert_eq!(setup.status, 201, "{}", setup.text);
    let admin = Who { person: Person { id: setup.json()["user"]["person_id"].as_str().unwrap().into(), name: "Ada Admin".into(), role: "admin".into() }, cookie: setup.cookie() };
    let member = |username: &str, name: &str, role: &str| {
        let made = http(port, "POST", "/api/auth/users", Some(&json!({"username": username, "password": "Passw0rd-long-1", "role": role, "display_name": name, "email": format!("{username}@demo.example")})), &admin.cookie);
        assert_eq!(made.status, 201, "{}", made.text);
        let login = http(port, "POST", "/api/auth/login", Some(&json!({"username": username, "password": "Passw0rd-long-1"})), "");
        Who { person: Person { id: made.json()["user"]["person_id"].as_str().unwrap().into(), name: name.into(), role: role.into() }, cookie: login.cookie() }
    };
    let (sam, lena, bob) = (member("sam", "Sam Hall", "member"), member("lena", "Lena Ruiz", "office"), member("bob", "Bob Ames", "member"));

    // Sam asks his agent for apps; the agent calls the tool exactly as it does in a chat.
    let lib = Arc::new(Mutex::new(Library::load(&cfg.data_dir)));
    let ask = |who: &Who, args: Value| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: cfg.data_dir.clone(), person_id: who.person.id.clone() };
        execute_tool_full(&cfg.person_config(&who.person), &ctx, "company_app", &args)
    };
    let page = || ask(&sam, json!({"action": "example"})).unwrap();
    let build = |name: &str, extra: Value| {
        let mut args = json!({"action": "build", "name": name, "description": "d", "html": page(), "seed": {"jobs": [{"title": "Pour slab", "status": "open"}]}});
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ask(&sam, args).unwrap();
        let all = http(port, "GET", "/api/decisions", None, &sam.cookie).json();
        all["decisions"].as_array().unwrap().iter().rev().find(|d| d["app_slug"].is_string() && d["status"] == "pending").unwrap().clone()
    };
    let board_card = build("Job board", json!({}));
    let board = board_card["app_slug"].as_str().unwrap().to_string();
    // Before the yes, only its author sees it.
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{board}/t/jobs"), None, &lena.cookie).status, 404);
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{board}/t/jobs"), None, &sam.cookie).status, 200);
    let yes = http(port, "POST", &format!("/api/decisions/{}/approve", board_card["id"].as_str().unwrap()), None, &sam.cookie);
    assert_eq!(yes.status, 200, "{}", yes.text);

    // The page: it carries the kit and its style, and its frame gives it no network, no cookies and no way out.
    let served = http(port, "GET", &format!("/api/company/apps/{board}/"), None, &lena.cookie);
    assert_eq!(served.status, 200);
    let csp = served.head.lines().find(|l| l.to_ascii_lowercase().starts_with("content-security-policy:")).unwrap().to_ascii_lowercase();
    assert!(csp.contains("sandbox allow-scripts allow-forms") && csp.contains("default-src 'none'") && !csp.contains("allow-same-origin") && !csp.contains("connect-src"), "{csp}");
    assert!(served.text.contains("window.Ergon = {") && !served.text.contains("/api/company/appkit/"), "kit and style come inside the page");

    // Who is using it comes from the sign-in, never from the page.
    let me = http(port, "GET", &format!("/api/company/apps/{board}/me"), None, &lena.cookie).json();
    assert_eq!((me["id"].as_str(), me["name"].as_str(), me["role"].as_str(), me["admin"].as_bool()), (Some(lena.person.id.as_str()), Some("Lena Ruiz"), Some("office"), Some(false)));
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{board}/me"), None, "").status, 401, "no sign-in, no app");
    let people = http(port, "GET", &format!("/api/company/apps/{board}/people"), None, &bob.cookie).json();
    let names: Vec<&str> = people["people"].as_array().unwrap().iter().filter_map(|p| p["name"].as_str()).collect();
    assert!(["Ada Admin", "Sam Hall", "Lena Ruiz", "Bob Ames"].iter().all(|n| names.contains(n)), "{names:?}");

    // A shared board: seed rows are there, a row says who added it, and anyone can change it.
    let rows = |slug: &str, who: &Who| http(port, "GET", &format!("/api/company/apps/{slug}/t/jobs"), None, &who.cookie).json()["rows"].as_array().cloned().unwrap_or_default();
    assert_eq!(rows(&board, &bob).len(), 1);
    let added = http(port, "POST", &format!("/api/company/apps/{board}/t/jobs"), Some(&json!({"rows": [{"title": "Frame wall", "status": "open", "_by": "sam"}]})), &lena.cookie);
    assert_eq!(added.status, 200, "{}", added.text);
    let row = added.json()["rows"][0].clone();
    assert_eq!((row["_by"].as_str(), row["_by_name"].as_str()), (Some(lena.person.id.as_str()), Some("Lena Ruiz")));
    let id = row["id"].as_str().unwrap();
    let set = http(port, "PATCH", &format!("/api/company/apps/{board}/t/jobs/{id}"), Some(&json!({"set": {"status": "done"}})), &bob.cookie);
    assert_eq!(set.status, 200, "{}", set.text);
    assert_eq!(rows(&board, &sam).iter().find(|r| r["id"] == id).unwrap()["status"], "done");
    let rev = http(port, "GET", &format!("/api/company/apps/{board}/t/jobs"), None, &sam.cookie).json()["rev"].as_u64().unwrap();
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{board}/t/jobs?have={rev}"), None, &sam.cookie).json()["same"], true);
    assert_eq!(http(port, "DELETE", &format!("/api/company/apps/{board}/t/jobs/{id}"), None, &bob.cookie).status, 200);
    assert_eq!(rows(&board, &bob).len(), 1);

    // An app of one's own rows, for the office only: the scope is asked for at build and takes hold with the yes.
    let sheets_card = build("Timesheets", json!({"rows": "own", "roles": ["office", "admin"]}));
    let sheets = sheets_card["app_slug"].as_str().unwrap().to_string();
    assert!(sheets_card["detail"].as_str().unwrap().contains("only their own rows for office, admin"));
    http(port, "POST", &format!("/api/decisions/{}/approve", sheets_card["id"].as_str().unwrap()), None, &sam.cookie);
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{sheets}/t/jobs"), None, &bob.cookie).status, 403, "an app for the office is not for a member");
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{sheets}/"), None, &bob.cookie).status, 403);
    assert!(rows(&sheets, &lena).is_empty(), "the seed rows are Sam's, not Lena's");
    let mine = http(port, "POST", &format!("/api/company/apps/{sheets}/t/jobs"), Some(&json!({"rows": [{"title": "Mon 8h"}]})), &lena.cookie).json()["rows"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(rows(&sheets, &lena).len(), 1);
    assert_eq!(rows(&sheets, &admin).len(), 2, "an administrator sees all of them");
    assert_eq!(http(port, "PATCH", &format!("/api/company/apps/{sheets}/t/jobs/{mine}"), Some(&json!({"set": {"title": "x"}})), &admin.cookie).status, 200);
    // One app never reads another's rows, even in a table of the same name.
    assert!(rows(&board, &lena).iter().all(|r| r["title"] != "Mon 8h" && r["title"] != "x"));
    assert_eq!(http(port, "GET", &format!("/api/company/apps/{board}/t/jobs/"), None, &lena.cookie).status, 404);
    assert_eq!(http(port, "GET", "/api/company/apps/no-such-app/t/jobs", None, &lena.cookie).status, 404);
    // Through the company database, an agent sees what its person would see in the apps, tagged with the app.
    let db = |who: &Who, q: &str| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: cfg.data_dir.clone(), person_id: who.person.id.clone() };
        execute_tool_full(&cfg.person_config(&who.person), &ctx, "query_company_db", &json!({"table": "apps", "query": q})).unwrap()
    };
    assert!(db(&lena, "Mon 8h").contains("Timesheets") || db(&lena, "x").contains("Timesheets"));
    assert!(!db(&bob, "Timesheets").contains("Mon 8h"));

    // Notes: to the owner, to a role, to a person; they land on Today and wake a phone.
    let note = |who: &Who, body: Value| http(port, "POST", &format!("/api/company/apps/{board}/notify"), Some(&body), &who.cookie);
    let sent = note(&lena, json!({"text": "Frame wall is on hold."}));
    assert_eq!((sent.status, sent.json()["sent"].as_u64()), (200, Some(1)), "{}", sent.text);
    let today = http(port, "GET", "/api/brief", None, &sam.cookie).json();
    let n = today["pending_decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "app_note").unwrap().clone();
    assert_eq!((n["summary"].as_str(), n["title"].as_str()), (Some("Frame wall is on hold."), Some("Job board")));
    let alert = http(port, "GET", "/api/push/alerts", None, &sam.cookie).json();
    assert_eq!(alert["alerts"][0]["body"], "Frame wall is on hold.", "{alert}");
    assert_eq!(note(&lena, json!({"text": "Frame wall is on hold."})).json()["sent"], 0, "the same note is not stacked twice");
    assert_eq!(note(&bob, json!({"text": "Need a crane Friday", "to": "office"})).json()["sent"], 1);
    assert!(http(port, "GET", "/api/brief", None, &lena.cookie).json()["pending_decisions"].as_array().unwrap().iter().any(|d| d["summary"] == "Need a crane Friday"));
    assert_eq!(note(&bob, json!({"text": "Hi", "to": lena.person.id})).json()["sent"], 1);
    assert_eq!(note(&sam, json!({"text": "I added this myself"})).json()["sent"], 0, "nobody is told about what they just did");
    assert_eq!(note(&bob, json!({"text": "Hi", "to": "nobody"})).status, 400);
    assert_eq!(note(&bob, json!({"text": "  "})).status, 400);
    assert!(http(port, "GET", "/api/brief", None, &admin.cookie).json()["pending_decisions"].as_array().unwrap().iter().all(|d| d["kind"] != "app_note"), "nobody else is told");
    // "Got it" settles the note like any other card.
    let got = http(port, "POST", &format!("/api/decisions/{}/approve", n["id"].as_str().unwrap()), None, &sam.cookie);
    assert_eq!(got.status, 200, "{}", got.text);
    let _ = std::fs::remove_dir_all(&root);
}
