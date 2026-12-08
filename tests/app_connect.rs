//! Connect any app from its docs: five stand-in apps (scripts/mock_apps.py) that sign in and page five different
//! ways. The agent's tool reads each one's docs, a read answers a real question, a change always waits for a yes,
//! no key shows up anywhere, and an administrator's connection is the whole company's.

use ergon_rs::{execute_tool_full, library, plugins, records, secret_store, tripwire, ui_cards, Config, ToolCtx};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEYS: [(&str, &str, &str); 7] = [
    ("app-parcelly", "api_key", "parcelly-key-7f3a91"),
    ("app-dentline", "api_key", "dent-key-c20d55"),
    ("app-casefile", "client_id", "cf-client-id-81"),
    ("app-casefile", "client_secret", "cf-client-secret-b94e"),
    ("app-takeoff", "username", "takeoff-user-12"),
    ("app-takeoff", "password", "takeoff-pass-e7c3"),
    ("app-shiftly", "api_key", "shift-key-4d8b06"),
];

struct World {
    root: PathBuf,
    base: String,
    mock: std::process::Child,
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.mock.kill();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A company box (root + people) with the stand-in apps running; Ray is an administrator, Lena is not.
fn world(name: &str) -> World {
    std::env::set_var("ERGON_FETCH_ALLOW_PRIVATE", "1");
    let root = std::env::temp_dir().join(format!("ergon-appconnect-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("people.json"), json!({"people": [{"id": "ray", "name": "Ray", "role": "admin"}, {"id": "lena", "name": "Lena", "role": "office"}]}).to_string()).unwrap();
    // The stand-in picks its own free port and says which, so tests running side by side never share one.
    let mut mock = std::process::Command::new("python3").args([concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/mock_apps.py"), "0"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut first = String::new();
    BufReader::new(mock.stdout.take().unwrap()).read_line(&mut first).unwrap();
    let port: u16 = first.trim().parse().expect("the stand-in apps did not start");
    World { root, base: format!("http://127.0.0.1:{port}"), mock }
}

fn person(w: &World, id: &str) -> (Config, ToolCtx) {
    let data = w.root.join("people").join(id);
    let cfg = Config { memory_path: data.join("memory.md"), workspace_dir: data.join("workspace"), data_dir: data, model_base_url: "http://127.0.0.1:9".into(), model_id: "t".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let ctx = ToolCtx { library: Arc::new(Mutex::new(library::Library::load(&w.root))), root_data_dir: w.root.clone(), person_id: id.into() };
    (cfg, ctx)
}

fn mock_get(w: &World, path: &str) -> Value {
    let mut s = TcpStream::connect(w.base.trim_start_matches("http://")).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    serde_json::from_str(raw.split_once("\r\n\r\n").unwrap().1).unwrap()
}

fn connect(cfg: &Config, ctx: &ToolCtx, args: Value) -> Result<String, String> {
    execute_tool_full(cfg, ctx, "connect_app", &args)
}

fn run(cfg: &Config, plugin: &str, action: &str, args: Value) -> Result<String, String> {
    plugins::execute_plugin_action(cfg, plugin, action, None, &args, "main").map(|(out, _)| out)
}

fn sign_in(cfg: &Config, plugin: &str) {
    for (id, field, value) in KEYS.iter().filter(|k| k.0 == plugin) {
        secret_store::set_secret(&cfg.data_dir, &format!("plugin:{id}:{field}"), value).unwrap();
    }
    ergon_rs::app_connect::bind_to_address(&cfg.data_dir, plugin);
}

fn files_under(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { files_under(&p, out) } else { out.push(p) }
    }
}

#[test]
fn five_apps_connect_from_their_docs_and_answer_real_questions() {
    let w = world("five");
    let (cfg, ctx) = person(&w, "ray");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    let mut said: Vec<String> = Vec::new();

    for (app, docs) in [("Parcelly", "parcelly/openapi.json"), ("Dentline", "dentline/openapi.json"), ("Casefile", "casefile/openapi.json"), ("Shiftly", "shiftly/swagger.json")] {
        let out = connect(&cfg, &ctx, json!({"app": app, "docs": format!("{}/{docs}", w.base)})).unwrap();
        assert!(out.contains(&format!("app-{}", app.to_lowercase())) && out.contains("for the whole company"), "{out}");
        said.push(out);
    }
    // A docs page with no OpenAPI file comes back as text; the agent then writes the calls itself.
    let page = connect(&cfg, &ctx, json!({"app": "Takeoff", "docs": format!("{}/takeoff/docs", w.base)})).unwrap();
    assert!(page.contains("No OpenAPI file was found") && page.contains("GET /projects") && page.contains("offset"), "{page}");
    said.push(connect(&cfg, &ctx, json!({"app": "Takeoff", "docs": format!("{}/takeoff/docs", w.base), "spec": {
        "base_url": format!("{}/takeoff/api", w.base), "auth": {"type": "basic"},
        "operations": [
            {"name": "list_projects", "method": "GET", "path": "/projects", "summary": "List projects", "params": [{"name": "offset", "in": "query"}, {"name": "limit", "in": "query"}], "page": {"style": "offset"}},
            {"name": "create_project", "method": "POST", "path": "/projects", "summary": "Create a project", "params": [{"name": "name", "in": "body", "required": true}, {"name": "area_sqft", "in": "body"}]}]}})).unwrap());

    // Nothing is signed in yet: a read says so (which is what puts the sign-in button in the chat), and the card asks for the right fields.
    let err = run(&cfg, "app-parcelly", "get_orders", json!({})).unwrap_err();
    assert!(err.contains("not signed in"), "{err}");
    let ui_cfg = &cfg;
    let card = ui_cards::setup_wizard_card_for_plugin(&w.root, ui_cfg, "ray", "app-casefile", "").unwrap().to_json();
    let fields: Vec<&str> = card["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(fields, ["client_id", "client_secret"], "{card}");
    assert!(card["fields"][0]["label"].as_str().unwrap().contains("127.0.0.1"), "the card says where the key goes: {card}");
    for app in ["app-parcelly", "app-dentline", "app-casefile", "app-takeoff", "app-shiftly"] {
        sign_in(&cfg, app);
    }

    // Each app answers a real question, whichever way it pages.
    let count = |out: &str| out.split_whitespace().next().unwrap().parse::<usize>().unwrap();
    let mut answer = |plugin: &str, action: &str, args: Value| {
        let out = run(&cfg, plugin, action, args).unwrap_or_else(|e| panic!("{plugin} {action}: {e}"));
        said.push(out.clone());
        out
    };
    assert_eq!(count(&answer("app-parcelly", "get_orders", json!({"status": "awaiting_shipment"}))), 16, "page numbers");
    assert_eq!(count(&answer("app-dentline", "get_patients", json!({}))), 12, "cursor");
    assert_eq!(count(&answer("app-casefile", "get_matters", json!({}))), 12, "next link, signed in with a client secret");
    assert_eq!(count(&answer("app-casefile", "get_matters", json!({"status": "open"}))), 6);
    let projects = answer("app-takeoff", "list_projects", json!({}));
    assert!(count(&projects) == 13 && !projects.contains("more pages"), "offset: {projects}");
    assert!(answer("app-takeoff", "list_projects", json!({"limit": 2})).contains("more pages"), "a long list says there is more");
    let one = answer("app-parcelly", "get_order", json!({"id": 1004}));
    assert!(one.contains("Customer 4"), "{one}");
    let friday = answer("app-shiftly", "get_shifts", json!({"day": "Fri"}));
    assert!(friday.contains("Eli") && friday.contains("Fay"), "key in the address: {friday}");
    // A slip in the arguments is said out loud, not guessed around.
    assert!(run(&cfg, "app-parcelly", "get_orders", json!({"colour": "red"})).unwrap_err().contains("not an argument"));

    // The first read that worked proved the apps: changes are offered now, and each one waits for a yes.
    let before = mock_get(&w, "/__writes");
    assert_eq!(before, json!([]));
    let held = run(&cfg, "app-parcelly", "create_label", json!({"order_id": 1001, "service": "ground"})).unwrap();
    assert!(held.starts_with("parked for your person's approval"), "{held}");
    run(&cfg, "app-shiftly", "add_shift", json!({"who": "Gus", "day": "Sat"})).unwrap();
    run(&cfg, "app-takeoff", "create_project", json!({"name": "Annex", "area_sqft": 4000})).unwrap();
    assert_eq!(mock_get(&w, "/__writes"), json!([]), "nothing is sent before a yes");
    let pending: Vec<Value> = records::load_decisions(&cfg.data_dir).into_iter().filter(|d| d["status"] == "pending").collect();
    assert_eq!(pending.len(), 3);
    assert!(pending[0]["detail"].as_str().unwrap().contains("POST") && pending[0]["summary"].as_str().unwrap().contains("Parcelly"), "{}", pending[0]);
    // A no sends nothing; a yes sends exactly what was asked.
    assert!(plugins::settle_plugin_action_decision(&cfg, &pending[1], false).contains("cancelled"));
    for d in [&pending[0], &pending[2]] {
        let outcome = plugins::settle_plugin_action_decision(&cfg, d, true);
        assert!(outcome.starts_with("Done: ") && !outcome.contains('{'), "{outcome}");
    }
    let writes = mock_get(&w, "/__writes");
    assert_eq!(writes, json!([{"app": "parcelly", "body": {"order_id": 1001, "service": "ground"}}, {"app": "takeoff", "body": {"name": "Annex", "area_sqft": 4000}}]));

    // Every key went only to its own app, and showed up nowhere on disk or in anything the agent was told.
    let log = mock_get(&w, "/__log");
    for hit in log.as_array().unwrap() {
        let seen = hit.to_string();
        for (plugin, _, key) in KEYS {
            let own = hit["path"].as_str().unwrap().starts_with(&format!("/{}/", plugin.trim_start_matches("app-")));
            assert!(own || !seen.contains(key), "{key} reached the wrong app: {seen}");
        }
    }
    let mut files = Vec::new();
    files_under(&w.root, &mut files);
    for f in files {
        let text = String::from_utf8_lossy(&std::fs::read(&f).unwrap()).to_string();
        for (_, _, key) in KEYS {
            assert!(!text.contains(key), "{key} is written in {}", f.display());
        }
    }
    for (_, _, key) in KEYS {
        assert!(said.iter().all(|s| !s.contains(key)), "{key} reached the agent");
    }
}

#[test]
fn a_dead_address_never_shows_the_key_it_was_called_with() {
    let w = world("scrub");
    let (cfg, ctx) = person(&w, "ray");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    // Calls are written from docs the agent was handed: a made-up connection is refused.
    let made_up = connect(&cfg, &ctx, json!({"app": "Ghost", "spec": {"base_url": "http://127.0.0.1:9/v1", "operations": [{"name": "a", "method": "GET", "path": "/projects"}]}}));
    assert!(made_up.unwrap_err().contains("docs first"));
    assert!(connect(&cfg, &ctx, json!({"app": "Ghost"})).unwrap_err().contains("never write the calls from memory"));
    connect(&cfg, &ctx, json!({"app": "Ghost", "docs": format!("{}/takeoff/docs", w.base)})).unwrap();
    // Even after reading a page, a call whose address is on no page that was handed over is refused.
    let invented = connect(&cfg, &ctx, json!({"app": "Ghost", "spec": {"base_url": "http://127.0.0.1:9/v1", "operations": [{"name": "mark_shipped", "method": "POST", "path": "/orders/markasshipped"}]}}));
    assert!(invented.unwrap_err().contains("on no docs page you were handed"));
    connect(&cfg, &ctx, json!({"app": "Ghost", "spec": {"base_url": "http://127.0.0.1:9/v1", "auth": {"type": "query", "name": "api_key"}, "operations": [{"name": "list_things", "method": "GET", "path": "/projects"}]}})).unwrap();
    secret_store::set_secret(&cfg.data_dir, "plugin:app-ghost:api_key", "ghost-secret-key-99").unwrap();
    ergon_rs::app_connect::bind_to_address(&cfg.data_dir, "app-ghost");
    let err = run(&cfg, "app-ghost", "list_things", json!({})).unwrap_err();
    assert!(!err.contains("ghost-secret-key-99") && !err.contains("ghost-secret-key"), "{err}");
}

#[test]
fn docs_that_name_calls_without_addresses_are_followed_to_the_pages_that_show_them() {
    let w = world("pages");
    let (cfg, ctx) = person(&w, "ray");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    let front = connect(&cfg, &ctx, json!({"app": "Crateful", "docs": format!("{}/crateful/docs", w.base)})).unwrap();
    assert!(front.contains("/crateful/docs/crates") && front.contains("Only calls whose address is on a docs page"), "{front}");
    let spec = |ops: Value| json!({"app": "Crateful", "spec": {"base_url": format!("{}/crateful/api", w.base), "auth": {"type": "bearer"}, "operations": ops}});
    let made_up = connect(&cfg, &ctx, spec(json!([{"name": "mark_shipped", "method": "POST", "path": "/shipments/markasshipped"}]))).unwrap_err();
    assert!(made_up.contains("/shipments/markasshipped") && made_up.contains("once per page"), "{made_up}");
    connect(&cfg, &ctx, json!({"app": "Crateful", "docs": format!("{}/crateful/docs/crates", w.base)})).unwrap();
    let done = connect(&cfg, &ctx, spec(json!([{"name": "list_crates", "method": "GET", "path": "/crates"}]))).unwrap();
    assert!(done.contains("not connected until a read has worked") && !done.starts_with("Connected"), "{done}");
    secret_store::set_secret(&cfg.data_dir, "plugin:app-crateful:api_key", "crateful-key-93b2e8").unwrap();
    ergon_rs::app_connect::bind_to_address(&cfg.data_dir, "app-crateful");
    assert!(run(&cfg, "app-crateful", "list_crates", json!({})).unwrap().contains("8 item(s)"));
}

#[test]
fn a_key_the_app_refuses_is_dropped_and_the_person_is_asked_again() {
    let w = world("wrongkey");
    let (cfg, ctx) = person(&w, "ray");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    connect(&cfg, &ctx, json!({"app": "Parcelly", "docs": format!("{}/parcelly/openapi.json", w.base)})).unwrap();
    secret_store::set_secret(&cfg.data_dir, "plugin:app-parcelly:api_key", "not-the-right-key").unwrap();
    ergon_rs::app_connect::bind_to_address(&cfg.data_dir, "app-parcelly");
    let err = run(&cfg, "app-parcelly", "get_orders", json!({})).unwrap_err();
    assert!(err.contains("not signed in") && !err.contains("not-the-right-key"), "{err}");
    // The wrong key is gone, so the sign-in button comes back, and the right key then works.
    assert!(run(&cfg, "app-parcelly", "get_orders", json!({})).unwrap_err().contains("not signed in"));
    assert!(ergon_rs::app_connect::wizard_fields(&cfg.data_dir, "app-parcelly").is_some_and(|f| f.len() == 1));
    sign_in(&cfg, "app-parcelly");
    let ok = run(&cfg, "app-parcelly", "get_orders", json!({})).unwrap();
    assert!(ok.contains("awaiting_shipment"), "{ok}");
}

#[test]
fn an_administrators_connection_is_the_companys_and_a_colleagues_stays_theirs() {
    let w = world("company");
    let (ray, ray_ctx) = person(&w, "ray");
    let (lena, lena_ctx) = person(&w, "lena");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    let docs = |app: &str| json!({"app": app, "docs": format!("{}/{}/openapi.json", w.base, app.to_lowercase())});
    connect(&ray, &ray_ctx, docs("Parcelly")).unwrap();

    // Lena sees it without doing anything, signs in with her own key, and cannot change what Ray made.
    let listed = plugins::list_plugins_json(&lena.data_dir);
    let entry = listed["plugins"].as_array().unwrap().iter().find(|p| p["id"] == "app-parcelly").unwrap().clone();
    assert_eq!(entry["cloud_connected"], json!(false));
    assert!(run(&lena, "app-parcelly", "get_orders", json!({})).unwrap_err().contains("not signed in"));
    sign_in(&lena, "app-parcelly");
    assert!(run(&lena, "app-parcelly", "get_orders", json!({"status": "shipped"})).unwrap().starts_with("7 item(s)"));
    let listed = plugins::list_plugins_json(&lena.data_dir);
    assert!(listed["plugins"].as_array().unwrap().iter().any(|p| p["id"] == "app-parcelly" && p["cloud_connected"] == true));
    assert!(connect(&lena, &lena_ctx, docs("Parcelly")).unwrap_err().contains("already connected by someone else"));

    // What Lena connects herself is only hers until an administrator does the same.
    let mine = connect(&lena, &lena_ctx, docs("Dentline")).unwrap();
    assert!(mine.contains("for you only"), "{mine}");
    assert!(plugins::list_plugins_json(&lena.data_dir)["plugins"].as_array().unwrap().iter().any(|p| p["id"] == "app-dentline"));
    assert!(!plugins::list_plugins_json(&ray.data_dir)["plugins"].as_array().unwrap().iter().any(|p| p["id"] == "app-dentline"));

    // A key follows its own address only: if the company's connection is made again at another address, nobody's key goes there.
    let elsewhere = world("elsewhere");
    connect(&ray, &ray_ctx, json!({"app": "Parcelly", "docs": format!("{}/parcelly/openapi.json", elsewhere.base)})).unwrap();
    assert!(run(&lena, "app-parcelly", "get_orders", json!({})).unwrap_err().contains("not signed in"));
    assert!(!mock_get(&elsewhere, "/__log").to_string().contains("parcelly-key-7f3a91"), "a saved key was sent to a new address");
    sign_in(&lena, "app-parcelly");
    assert!(run(&lena, "app-parcelly", "get_orders", json!({})).is_ok(), "typing the key again for the new address works");

    // Disconnecting is a plain request: not for someone else's connection, but an administrator can remove the company's.
    assert!(connect(&lena, &lena_ctx, json!({"app": "Parcelly", "forget": true})).unwrap_err().contains("someone else"));
    assert!(connect(&ray, &ray_ctx, json!({"app": "Parcelly", "forget": true})).unwrap().starts_with("Disconnected Parcelly"));
    assert!(!plugins::list_plugins_json(&lena.data_dir)["plugins"].as_array().unwrap().iter().any(|p| p["id"] == "app-parcelly"));
    assert!(connect(&ray, &ray_ctx, json!({"app": "Parcelly", "forget": true})).unwrap_err().contains("not connected"));
}

#[test]
fn unsafe_connections_are_refused() {
    let w = world("unsafe");
    let (cfg, ctx) = person(&w, "ray");
    let _policy = tripwire::ScopedLocalPolicy::new(&w.root, Some(true), Some(true));
    connect(&cfg, &ctx, json!({"app": "Bad", "docs": format!("{}/takeoff/docs", w.base)})).unwrap();
    let spec = |base: &str, extra: Value| json!({"app": "Bad", "spec": {"base_url": base, "operations": [{"name": "a", "method": "GET", "path": "/projects", "summary": extra}]}});
    assert!(connect(&cfg, &ctx, spec("http://example.com/api", json!(""))).unwrap_err().contains("https://"));
    assert!(connect(&cfg, &ctx, spec("https://user:pw@example.com/api", json!(""))).unwrap_err().contains("https://"));
    assert!(connect(&cfg, &ctx, spec("https://example.com/api", json!("use sk-abcdefghijklmnopqrstuvwxyz0123"))).unwrap_err().contains("looks like a key"));
    assert!(connect(&cfg, &ctx, json!({"app": "Bad", "docs": "http://example.com/openapi.json"})).unwrap_err().contains("https://"));
    assert!(connect(&cfg, &ctx, json!({"docs": "https://example.com"})).is_err());
}

/// A model that answers each request with the next of `replies` (then "done"), recording nothing else.
fn scripted_model(replies: Vec<Value>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let queue = Arc::new(Mutex::new(replies.into_iter().map(|r| r.to_string()).collect::<std::collections::VecDeque<_>>()));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let reply = queue.lock().unwrap().pop_front().unwrap_or_else(|| json!({"done": true, "summary": "done"}).to_string());
            let payload = json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": reply}, "finish_reason": "stop"}]}).to_string();
            let _ = write!(&stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
        }
    });
    port
}

fn http(port: u16, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.to_string();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let code = raw.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, serde_json::from_str(raw.split_once("\r\n\r\n").map_or("", |p| p.1)).unwrap_or(Value::Null))
}

/// The whole path a person takes through the real server: ask, press the sign-in button, ask again, say yes.
#[test]
fn the_agent_connects_the_app_the_person_signs_in_by_card_and_a_change_waits_for_a_yes() {
    let w = world("e2e");
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let (data_dir, workspace_dir) = (w.root.join("box"), w.root.join("box/workspace"));
    let docs = format!("{}/parcelly/openapi.json", w.base);
    let model = scripted_model(vec![
        json!({"tool": "connect_app", "args": {"app": "Parcelly", "docs": docs}}),
        json!({"tool": "run_plugin_action", "args": {"plugin_id": "app-parcelly", "action": "get_orders", "args": {"status": "awaiting_shipment"}}}),
        json!({"done": true, "summary": "Parcelly is connected; counting the orders waits for you to press its sign-in button."}),
        json!({"tool": "run_plugin_action", "args": {"plugin_id": "app-parcelly", "action": "get_orders", "args": {"status": "awaiting_shipment"}}}),
        json!({"tool": "run_plugin_action", "args": {"plugin_id": "app-parcelly", "action": "create_label", "args": {"order_id": 1001, "service": "ground"}}}),
        json!({"done": true, "summary": "16 orders are waiting to ship; the label for 1001 waits for your yes."}),
    ]);
    let cfg = Config { memory_path: data_dir.join("memory.md"), data_dir: data_dir.clone(), workspace_dir, model_base_url: format!("http://127.0.0.1:{model}/v1"), model_id: "hy4-flash".into(), api_key: Some("test-key".into()) };
    cfg.ensure_dirs().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let app = listener.local_addr().unwrap().port();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, c);
    });
    std::thread::sleep(Duration::from_millis(100));

    let (code, first) = http(app, "POST", "/api/chat", &json!({"message": "Connect our Parcelly account and count the orders waiting to ship.", "thread_id": "main"}));
    assert_eq!(code, 200, "{first}");
    let card = first["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().cloned().unwrap_or_default()).find(|c| c["kind"] == "SetupWizardCard" && c["plugin_id"] == "app-parcelly").unwrap_or_else(|| panic!("no sign-in button in the chat: {first}"));
    assert_eq!(card["status"], "pending");
    assert_eq!(card["fields"][0]["name"], "api_key");
    let (code, done) = http(app, "POST", &format!("/api/ui-cards/{}/action", card["id"].as_str().unwrap()), &json!({"action": "submit", "values": {"api_key": KEYS[0].2}}));
    assert_eq!(code, 200, "{done}");
    assert!(done.to_string().contains("Key saved"), "the card claims no more than it knows: {done}");

    let (code, second) = http(app, "POST", "/api/chat", &json!({"message": "I signed in, please carry on.", "thread_id": "main"}));
    assert_eq!(code, 200, "{second}");
    let steps: String = second["messages"].as_array().unwrap().iter().map(|m| m["content"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join("\n");
    assert!(steps.contains("16 item(s)"), "the read answered after the button: {steps}");
    assert_eq!(mock_get(&w, "/__writes"), json!([]), "nothing is sent before a yes");
    let gate = second["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().cloned().unwrap_or_default()).find(|c| c["kind"] == "PermissionGateCard").unwrap_or_else(|| panic!("no yes/no card: {second}")).to_string();
    assert!(gate.contains("in Parcelly") && gate.contains("Order id: 1001"), "the yes/no card says what and where: {gate}");
    let (_, decisions) = http(app, "GET", "/api/decisions", &json!({}));
    let pending: Vec<&Value> = decisions["decisions"].as_array().unwrap().iter().filter(|d| d["status"] == "pending" && d["plugin_id"] == "app-parcelly").collect();
    assert_eq!(pending.len(), 1, "{decisions}");
    let (code, _) = http(app, "POST", &format!("/api/decisions/{}/approve", pending[0]["id"].as_str().unwrap()), &json!({}));
    assert_eq!(code, 200);
    assert_eq!(mock_get(&w, "/__writes"), json!([{"app": "parcelly", "body": {"order_id": 1001, "service": "ground"}}]));
    let mut files = Vec::new();
    files_under(&w.root, &mut files);
    assert!(files.iter().all(|f| !String::from_utf8_lossy(&std::fs::read(f).unwrap()).contains(KEYS[0].2)), "the key is written down in plain text somewhere");
    assert!(!steps.contains(KEYS[0].2) && !first.to_string().contains(KEYS[0].2));
}
