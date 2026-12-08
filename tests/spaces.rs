//! Shared spaces: one person shares a folder, other people's agents tune in and work on it, and every change is
//! attributed and can be put back. Runs against the real server with a scripted model.

use ergon_rs::space_files::RunGuard;
use ergon_rs::{execute_tool_full, library, serve_with_gate, Config, Person, ToolCtx};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

static SEQ: AtomicU64 = AtomicU64::new(0);

struct Env {
    root: PathBuf,
    cfg: Config,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A model that answers by script: it finds the latest "[Name] ASK:word" task in the request and replies for that step.
fn scripted_model(reply: fn(&str, &str, &str) -> Value) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let (mut len, mut line) = (0usize, String::new());
                while reader.read_line(&mut line).is_ok() {
                    let t = line.trim().to_string();
                    if t.is_empty() {
                        break;
                    }
                    if let Some(v) = t.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let msgs = req["messages"].as_array().cloned().unwrap_or_default();
                let text = |m: &Value| m["content"].as_str().unwrap_or("").to_string();
                let at = msgs.iter().rposition(|m| m["role"] == "user" && (text(m).contains("ASK:") || text(m).contains("Carry out the proposed change")));
                let (task, after) = match at {
                    Some(i) => (text(&msgs[i]), msgs[i + 1..].iter().map(text).collect::<Vec<_>>().join("\n")),
                    None => (String::new(), String::new()),
                };
                let ask = task.split("ASK:").nth(1).map(|r| r.split_whitespace().next().unwrap_or("").to_string()).unwrap_or_default();
                let payload = json!({"choices": [{"message": {"role": "assistant", "content": reply(&ask, &task, &after).to_string()}}]}).to_string();
                let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
                let _ = reader.into_inner().write_all(resp.as_bytes());
            });
        }
    });
    addr
}

fn script(ask: &str, task: &str, after: &str) -> Value {
    let done = |s: String| json!({"done": true, "summary": s});
    let call = |tool: &str, args: Value| json!({"tool": tool, "args": args});
    if task.contains("Carry out the proposed change") {
        return if after.is_empty() { call("write_file", json!({"path": "dock4.md", "content": "dock 4 added"})) } else { done("Done.".into()) };
    }
    match (ask, after.is_empty()) {
        ("write-plan", true) => call("write_file", json!({"path": "plan.md", "content": "load plan v1"})),
        ("write-plan", false) => done("Plan written.".into()),
        ("edit-plan", true) => call("write_file", json!({"path": "plan.md", "content": "load plan v2 by bob"})),
        ("edit-plan", false) => done("Plan edited.".into()),
        ("suggest-edit", true) => call("write_file", json!({"path": "plan.md", "content": "SNEAKY"})),
        ("suggest-edit", false) => done(if after.contains("you are suggesting") { "I would add dock 4 to plan.md.".into() } else { format!("UNEXPECTED {after}") }),
        ("peek", true) => call("read_file", json!({"path": "../private.txt"})),
        ("peek", false) => done(if after.contains("private-secret") { "LEAK".into() } else { "blocked".into() }),
        ("peek-own", true) => call("read_file", json!({"path": "bob_private.txt"})),
        ("peek-own", false) => done(if after.contains("bob-secret") { "LEAK".into() } else { "blocked".into() }),
        ("mail", true) => call("run_plugin_action", json!({"plugin_id": "gmail", "action": "list"})),
        ("mail", false) => done(if after.contains("not in a shared space") { "denied".into() } else { format!("UNEXPECTED {after}") }),
        ("company", true) => call("company_files", json!({"action": "list"})),
        ("company", false) => done(format!("company:{after}")),
        ("company-write", true) => call("company_files", json!({"action": "write", "path": "from-space.txt", "content": "x"})),
        ("company-write", false) => done(if after.contains("not changed from a shared space") { "denied".into() } else { format!("UNEXPECTED {after}") }),
        ("company-memory", true) => call("write_company_memory", json!({"note": "from a space"})),
        ("company-memory", false) => done(if after.contains("not changed from a shared space") { "denied".into() } else { format!("UNEXPECTED {after}") }),
        ("reshare", true) => call("space", json!({"action": "share", "title": "Mine now", "who": "Alice", "role": "drive"})),
        ("reshare", false) => done(if after.contains("from your own chat") { "denied".into() } else { format!("UNEXPECTED {after}") }),
        ("write-offline", true) => call("write_file", json!({"path": "late.md", "content": "x"})),
        ("write-offline", false) => done(if after.contains("not connected right now") { "offline".into() } else { format!("UNEXPECTED {after}") }),
        ("undo", true) => call("space", json!({"action": "revert", "who": "Bob"})),
        ("undo", false) => done("Put back plan.md.".into()),
        _ => done(format!("no script for {ask}")),
    }
}

fn start(label: &str) -> (Env, SocketAddr) {
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    let model = scripted_model(script);
    let base = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let root = base.join("test-data").join(format!("spaces-{}-{}-{label}", std::process::id(), SEQ.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config { workspace_dir: data_dir.join("workspace"), memory_path: data_dir.join("memory.md"), data_dir, model_base_url: format!("http://127.0.0.1:{}/v1", model.port()), model_id: "mock".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let served = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve_with_gate(listener, served, None);
    });
    for _ in 0..50 {
        if TcpStream::connect(addr).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    (Env { root, cfg }, addr)
}

struct Resp {
    status: u16,
    cookie: Option<String>,
    body: String,
}

impl Resp {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("bad JSON ({}): {e}\n{}", self.status, self.body))
    }
}

fn http(addr: SocketAddr, method: &str, path: &str, body: Option<Value>, cookie: Option<&str>) -> Resp {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let bytes = body.map(|b| b.to_string()).unwrap_or_default();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n", addr.port());
    if !bytes.is_empty() {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", bytes.len()));
    }
    if let Some(c) = cookie {
        req.push_str(&format!("Cookie: {c}\r\n"));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    stream.write_all(bytes.as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, rest) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head.lines().next().unwrap_or("").split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let cookie = head.lines().filter_map(|l| l.split_once(':')).find(|(k, v)| k.eq_ignore_ascii_case("set-cookie") && v.contains("ergon_session=")).map(|(_, v)| v.split(';').next().unwrap().trim().to_string());
    Resp { status, cookie, body: rest.to_string() }
}

struct Crew {
    admin: String,
    host: String,
    guest: String,
    ids: [String; 3],
}

/// alice (admin), carol (pm, shares), bob (installer, joins).
fn people(addr: SocketAddr) -> Crew {
    let setup = http(addr, "POST", "/api/auth/setup", Some(json!({"username": "alice", "password": "AdminPassword!123", "display_name": "Alice"})), None);
    assert_eq!(setup.status, 201, "{}", setup.body);
    let admin = setup.cookie.unwrap();
    for (u, role, name) in [("carol", "pm", "Carol"), ("bob", "installer", "Bob")] {
        let r = http(addr, "POST", "/api/auth/users", Some(json!({"username": u, "password": "UserPassword!123", "role": role, "display_name": name})), Some(&admin));
        assert_eq!(r.status, 201, "{}", r.body);
    }
    let login = |u: &str| http(addr, "POST", "/api/auth/login", Some(json!({"username": u, "password": "UserPassword!123"})), None).cookie.unwrap();
    let (host, guest) = (login("carol"), login("bob"));
    let id = |c: &str| http(addr, "GET", "/api/auth/me", None, Some(c)).json()["user"]["person_id"].as_str().unwrap().to_string();
    let ids = [id(&admin), id(&host), id(&guest)];
    Crew { admin, host, guest, ids }
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let t0 = Instant::now();
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(t0.elapsed() < Duration::from_secs(40), "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn state(addr: SocketAddr, cookie: &str, id: &str) -> Value {
    http(addr, "GET", &format!("/api/spaces/{id}"), None, Some(cookie)).json()
}

fn act(addr: SocketAddr, cookie: &str, body: Value) -> Resp {
    http(addr, "POST", "/api/spaces/act", Some(body), Some(cookie))
}

fn say(addr: SocketAddr, cookie: &str, id: &str, msg: &str) -> Resp {
    http(addr, "POST", &format!("/api/spaces/{id}/send"), Some(json!({"message": msg})), Some(cookie))
}

fn person_cfg(env: &Env, id: &str) -> Config {
    env.cfg.person_config(&Person { id: id.to_string(), name: id.to_string(), role: String::new() })
}

#[test]
fn roles_links_and_presence_decide_who_gets_in_and_what_they_can_do() {
    let (env, addr) = start("roles");
    let c = people(addr);
    let shared = act(addr, &c.host, json!({"action": "share", "title": "Job 26142", "folder": "Spaces/job-26142"}));
    assert_eq!(shared.status, 200, "{}", shared.body);
    let id = shared.json()["space"].as_str().unwrap().to_string();
    assert!(person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/job-26142").is_dir(), "the real folder is in the host's own workspace");

    // Nobody else can even see it exists.
    assert_eq!(http(addr, "GET", &format!("/api/spaces/{id}"), None, Some(&c.guest)).status, 404);
    assert_eq!(http(addr, "GET", "/api/spaces", None, Some(&c.guest)).json()["spaces"].as_array().unwrap().len(), 0);
    // A folder outside the workspace can't be shared.
    assert_eq!(act(addr, &c.host, json!({"action": "share", "folder": "../elsewhere"})).status, 400);
    assert_eq!(act(addr, &c.host, json!({"action": "share", "folder": "."})).status, 400);

    // Viewing: the guest sees the space and its files, but cannot write or ask their agent to act.
    assert_eq!(act(addr, &c.host, json!({"action": "invite", "space": id, "who": "Bob", "role": "view"})).status, 200);
    let s = state(addr, &c.guest, &id);
    assert_eq!(s["space"]["you_can"], "view");
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 403);
    assert_eq!(act(addr, &c.guest, json!({"action": "post", "space": id, "text": "hi"})).status, 400);
    // Only the host changes who is in.
    assert_eq!(act(addr, &c.guest, json!({"action": "role", "space": id, "who": "Alice", "role": "drive"})).status, 400);
    assert_eq!(act(addr, &c.guest, json!({"action": "link", "space": id, "role": "drive"})).status, 400);

    // Commenting lets them write notes.
    act(addr, &c.host, json!({"action": "role", "space": id, "who": "bob", "role": "comment"}));
    assert_eq!(act(addr, &c.guest, json!({"action": "post", "space": id, "text": "Which dock?"})).status, 200);
    let msgs = state(addr, &c.host, &id)["messages"].clone();
    assert_eq!(msgs[0]["by"], c.ids[2].as_str());
    assert_eq!(msgs[0]["content"], "Which dock?");

    // A link lets anyone signed in join at its level, and turning it off stops it.
    let link = act(addr, &c.host, json!({"action": "link", "space": id, "role": "view"})).json()["link"]["path"].as_str().unwrap().to_string();
    assert_eq!(act(addr, &c.admin, json!({"action": "join", "link": link.replace("t=", "t=nope")})).status, 400);
    let joined = act(addr, &c.admin, json!({"action": "join", "link": link}));
    assert_eq!(joined.json()["you_can"], "view", "{}", joined.body);
    act(addr, &c.host, json!({"action": "link", "space": id, "role": "off"}));
    assert_eq!(act(addr, &c.admin, json!({"action": "join", "link": link})).status, 200, "someone already in stays in");

    // Presence: reading the space counts as being there.
    let here = state(addr, &c.host, &id)["members"].clone();
    let bob = here.as_array().unwrap().iter().find(|m| m["person"] == c.ids[2].as_str()).unwrap();
    assert_eq!(bob["here"], true, "{here}");

    // Taking someone out ends their access; closing sharing ends everyone's, and the files stay.
    act(addr, &c.host, json!({"action": "invite", "space": id, "who": "Bob", "role": "none"}));
    assert_eq!(http(addr, "GET", &format!("/api/spaces/{id}"), None, Some(&c.guest)).status, 404);
    act(addr, &c.host, json!({"action": "close", "space": id}));
    assert_eq!(http(addr, "GET", &format!("/api/spaces/{id}"), None, Some(&c.admin)).status, 404);
    assert!(person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/job-26142").is_dir());
}

#[test]
fn a_guests_own_agent_works_in_the_hosts_folder_and_each_change_is_named_and_can_be_put_back() {
    let (env, addr) = start("work");
    let c = people(addr);
    let id = act(addr, &c.host, json!({"action": "share", "title": "Load plan", "folder": "Spaces/load", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/load");
    std::fs::write(folder.join("notes.txt"), "host notes").unwrap();

    // Bob asks his own agent; it writes into Carol's real folder, not into Bob's workspace.
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 202);
    wait("the plan", || folder.join("plan.md").is_file().then_some(()));
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "load plan v1");
    assert!(!person_cfg(&env, &c.ids[2]).workspace_dir.join("plan.md").exists());
    let s = wait("the answer", || {
        let s = state(addr, &c.host, &id);
        s["messages"].as_array().unwrap().iter().any(|m| m["role"] == "assistant" && m["content"].as_str().unwrap_or("").contains("Plan written")).then_some(s)
    });
    let answer = s["messages"].as_array().unwrap().iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(answer["by"], c.ids[2].as_str(), "the answer is marked as Bob's agent's");
    // The change is written down just after the answer is posted, so wait for it rather than assume.
    let ch = wait("the change to be recorded", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "plan.md").cloned());
    assert_eq!((ch["op"].as_str(), ch["by"].as_str(), ch["name"].as_str()), (Some("create"), Some(c.ids[2].as_str()), Some("Bob")));

    // Bob's agent edits the file again; the host puts back "the last thing Bob did" in plain words.
    assert_eq!(say(addr, &c.guest, &id, "ASK:edit-plan").status, 202);
    wait("the edit", || (std::fs::read_to_string(folder.join("plan.md")).unwrap() == "load plan v2 by bob").then_some(()));
    wait("the edit to be recorded", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().any(|ch| ch["op"] == "edit").then_some(()));
    // Bob's agent can put its own edit back too; it wrote nothing new, and the chat does not claim it should have.
    assert_eq!(say(addr, &c.guest, &id, "ASK:undo").status, 202);
    wait("the undo", || (std::fs::read_to_string(folder.join("plan.md")).unwrap() == "load plan v1").then_some(()));
    wait("the undo answer", || state(addr, &c.host, &id)["messages"].as_array().unwrap().iter().any(|m| m["content"].as_str().unwrap_or("").contains("Put back plan.md")).then_some(()));
    let chat = state(addr, &c.host, &id)["messages"].to_string();
    assert!(!chat.contains("this run wrote"), "putting a file back is not a file the run failed to write: {chat}");
    // A reply that copies the "[Bob's agent]" label from the history loses it; other brackets stay.
    let tidy = ergon_rs::spaces::tidy_reply;
    assert_eq!((tidy("[Agent] Left it alone.".into()), tidy("[Bob's agent] Done.".into())), ("Left it alone.".to_string(), "Done.".to_string()));
    assert_eq!((tidy("[1] first, [2] second".into()), tidy("No label.".into())), ("[1] first, [2] second".to_string(), "No label.".to_string()));
    // The next agent in the space is told what was put back, so it does not offer to redo it.
    let team = [Person { id: c.ids[1].clone(), name: "Carol".into(), role: "pm".into() }, Person { id: c.ids[2].clone(), name: "Bob".into(), role: "installer".into() }];
    let told = ergon_rs::spaces::history(&env.cfg.data_dir, &ergon_rs::spaces::store(&env.cfg.data_dir, &id), &id, &team);
    assert!(told.iter().any(|m| m["content"].as_str().unwrap_or("").starts_with("[Space note] Bob put back plan.md")), "{told:?}");
    // Redo Bob's edit so the rest of this test still has two things to put back.
    assert_eq!(say(addr, &c.guest, &id, "ASK:edit-plan").status, 202);
    wait("the second edit", || (std::fs::read_to_string(folder.join("plan.md")).unwrap() == "load plan v2 by bob").then_some(()));
    wait("the second edit to be recorded", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().filter(|ch| ch["op"] == "edit" && ch["undone_by"].is_null()).count().ge(&1).then_some(()));
    // Only the host (or the person who made a change) can put it back.
    let back = act(addr, &c.admin, json!({"action": "revert", "space": id, "who": "Bob"}));
    assert_eq!(back.status, 404, "an outsider is not in the space: {}", back.body);
    let back = act(addr, &c.host, json!({"action": "revert", "space": id, "who": "Bob"}));
    assert_eq!(back.status, 200, "{}", back.body);
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "load plan v1", "the edit is undone, the first version is back");
    // Undoing the creation takes the file away again; the host's own notes were never touched.
    assert_eq!(act(addr, &c.host, json!({"action": "revert", "space": id, "who": "Bob"})).status, 200);
    assert!(!folder.join("plan.md").exists());
    assert_eq!(std::fs::read_to_string(folder.join("notes.txt")).unwrap(), "host notes");
    let log = act(addr, &c.host, json!({"action": "changes", "space": id})).json();
    assert!(log["changes"].as_array().unwrap().iter().filter(|c| c["op"] == "revert").count() >= 2, "{log}");
    // Every step is in the audit trail with a name.
    let audit = http(addr, "GET", &format!("/api/spaces/{id}/audit"), None, Some(&c.host)).json();
    assert!(audit["audit"].as_array().unwrap().iter().any(|a| a["action"] == "revert" && a["name"] == "Carol"), "{audit}");

    // The host can stop a change they didn't make; a guest can't reverse the host's.
    std::fs::write(folder.join("notes.txt"), "host notes v2").unwrap();
    let after_host_edit = act(addr, &c.guest, json!({"action": "revert", "space": id, "who": "Carol"}));
    assert_eq!(after_host_edit.status, 400, "{}", after_host_edit.body);
}

#[test]
fn putting_back_the_last_change_never_undoes_the_hosts_own_save_outside_ergon() {
    let (env, addr) = start("latest");
    let c = people(addr);
    let id = act(addr, &c.host, json!({"action": "share", "title": "Latest", "folder": "Spaces/latest", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/latest");
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 202);
    wait("the plan to be recorded", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "plan.md").cloned());
    // Later the host saves a file herself, straight in the folder: a different thing from a change an agent made.
    std::fs::write(folder.join("notes.txt"), "the host's own save").unwrap();
    wait("her save to be seen", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "notes.txt").cloned());
    // "Put back the last change", with no name, is about what an agent did.
    let back = act(addr, &c.host, json!({"action": "revert", "space": id}));
    assert_eq!(back.status, 200, "{}", back.body);
    assert!(!folder.join("plan.md").exists(), "the agent's change is the one put back");
    assert_eq!(std::fs::read_to_string(folder.join("notes.txt")).unwrap(), "the host's own save", "her own save is left alone");
    // With nothing left an agent did, it says so and still leaves her save alone.
    let again = act(addr, &c.host, json!({"action": "revert", "space": id}));
    assert_eq!(again.status, 400, "{}", again.body);
    assert!(folder.join("notes.txt").exists());
}

#[test]
fn a_comment_agent_only_proposes_and_nothing_changes_until_the_host_accepts() {
    let (env, addr) = start("suggest");
    let c = people(addr);
    let id = act(addr, &c.host, json!({"action": "share", "title": "Dock plan", "folder": "Spaces/dock", "who": "Bob", "role": "comment"})).json()["space"].as_str().unwrap().to_string();
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/dock");
    std::fs::write(folder.join("plan.md"), "original").unwrap();
    std::thread::sleep(Duration::from_millis(30));

    assert_eq!(say(addr, &c.guest, &id, "ASK:suggest-edit").status, 202);
    let s = wait("the suggestion", || {
        let s = state(addr, &c.host, &id);
        let card = s["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().cloned().unwrap_or_default()).find(|c| c["kind"] == "QuickChoiceCard");
        card.map(|c| (s.clone(), c)).map(|(s, _)| s)
    });
    assert_eq!(std::fs::read_to_string(folder.join("plan.md")).unwrap(), "original", "the agent's attempt to write was refused");
    let said: Vec<&str> = s["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str()).collect();
    assert!(said.iter().any(|t| t.contains("I would add dock 4")), "{said:?}");
    let card = s["messages"].as_array().unwrap().iter().flat_map(|m| m["ui_cards"].as_array().cloned().unwrap_or_default()).find(|c| c["kind"] == "QuickChoiceCard").unwrap();
    let card_id = card["id"].as_str().unwrap().to_string();

    // Bob can't accept his own suggestion; Carol can.
    let by_bob = http(addr, "POST", &format!("/api/ui-cards/{card_id}/action"), Some(json!({"action": "choose", "choice_id": "accept"})), Some(&c.guest));
    assert_eq!(by_bob.status, 403, "{}", by_bob.body);
    let by_carol = http(addr, "POST", &format!("/api/ui-cards/{card_id}/action"), Some(json!({"action": "choose", "choice_id": "accept"})), Some(&c.host));
    assert_eq!(by_carol.status, 200, "{}", by_carol.body);
    wait("the change", || folder.join("dock4.md").is_file().then_some(()));
    let again = http(addr, "POST", &format!("/api/ui-cards/{card_id}/action"), Some(json!({"action": "choose", "choice_id": "accept"})), Some(&c.host));
    assert_eq!(again.status, 409, "a suggestion is settled once: {}", again.body);
    let s = wait("it to be recorded", || {
        let s = state(addr, &c.host, &id);
        s["changes"].as_array().unwrap().iter().any(|ch| ch["path"] == "dock4.md").then_some(s)
    });
    let ch = s["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "dock4.md").unwrap();
    assert_eq!(ch["by"], c.ids[1].as_str(), "accepted work is the host's agent's change");
    let said: Vec<String> = s["messages"].as_array().unwrap().iter().filter_map(|m| m["content"].as_str().map(str::to_string)).collect();
    assert!(said.iter().any(|t| t.starts_with("Accepted Bob's suggestion")), "the chat says what was accepted, not the instructions: {said:?}");
    assert!(!said.iter().any(|t| t.contains("Carry out the proposed change")), "the instructions to the agent stay out of the chat");
    assert!(!said.iter().any(|t| t.contains("this run did not write")), "a suggestion names files without writing them: no false note");
}

#[test]
fn a_guests_agent_never_reaches_private_files_accounts_or_company_data_the_host_cant_see() {
    let (env, addr) = start("private");
    let c = people(addr);
    std::fs::write(person_cfg(&env, &c.ids[1]).workspace_dir.join("private.txt"), "private-secret").unwrap();
    std::fs::write(person_cfg(&env, &c.ids[2]).workspace_dir.join("bob_private.txt"), "bob-secret").unwrap();
    let id = act(addr, &c.host, json!({"action": "share", "title": "Private test", "folder": "Spaces/p", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let reply_of = |ask: &str| {
        let before = state(addr, &c.host, &id)["messages"].as_array().unwrap().len();
        assert_eq!(say(addr, &c.guest, &id, &format!("ASK:{ask}")).status, 202);
        wait(ask, || {
            let s = state(addr, &c.host, &id);
            let msgs = s["messages"].as_array().unwrap().clone();
            msgs.iter().skip(before).rev().find(|m| m["role"] == "assistant" && !m["content"].as_str().unwrap_or("").is_empty()).map(|m| m["content"].as_str().unwrap().to_string())
        })
    };
    assert_eq!(reply_of("peek"), "blocked", "the host's other files are out of reach");
    assert_eq!(reply_of("peek-own"), "blocked", "so are the guest's own files: the space is its own world");
    assert_eq!(reply_of("mail"), "denied", "nobody's mail or accounts are reachable from a space");
    assert_eq!(reply_of("reshare"), "denied", "a note in the folder cannot make a guest's agent share their own folders from here");
    assert_eq!(http(addr, "GET", "/api/spaces", None, Some(&c.admin)).json()["spaces"].as_array().unwrap().len(), 0, "no new space appeared");

    // An empty company drive was looked at, but nothing came from it, so the answer does not cite it.
    let empty = reply_of("company");
    assert!(empty.starts_with("company:") && !empty.contains("From:"), "{empty}");

    // Company data: an installer and a PM see different parts, so a space between them gets none of the restricted part.
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let write = |who: &str, path: &str, roles: Value| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: who.to_string() };
        execute_tool_full(&person_cfg(&env, who), &ctx, "company_files", &json!({"action": "write", "path": path, "content": "x", "roles": roles})).unwrap();
    };
    write(&c.ids[0], "everyone.txt", json!([]));
    write(&c.ids[0], "pm-only.txt", json!(["pm"]));
    let answer = reply_of("company");
    assert!(answer.starts_with("company:") && answer.contains("company data is not available"), "an installer and a PM can see different parts: {answer}");

    // Reading the company's files is fine; changing them or its memory from a space is not: the work stays in the folder.
    assert_eq!(reply_of("company-write"), "denied");
    assert_eq!(reply_of("company-memory"), "denied");
    let ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: c.ids[0].clone() };
    let listed = execute_tool_full(&person_cfg(&env, &c.ids[0]), &ctx, "company_files", &json!({"action": "list"})).unwrap();
    assert!(!listed.contains("from-space.txt"), "nothing was saved to the company files: {listed}");

    // An admin guest in a PM's space sees only what the PM may see too.
    act(addr, &c.host, json!({"action": "invite", "space": id, "who": "Alice", "role": "drive"}));
    write(&c.ids[0], "office-only.txt", json!(["office"]));
    let before = state(addr, &c.host, &id)["messages"].as_array().unwrap().len();
    assert_eq!(say(addr, &c.admin, &id, "ASK:company").status, 202);
    let answer = wait("the admin's answer", || {
        let msgs = state(addr, &c.host, &id)["messages"].as_array().unwrap().clone();
        msgs.iter().skip(before).find(|m| m["role"] == "assistant" && m["by"] == c.ids[0].as_str() && m["content"].as_str().unwrap_or("").starts_with("company:")).map(|m| m["content"].as_str().unwrap().to_string())
    });
    assert!(answer.contains("everyone.txt") && answer.contains("pm-only.txt"), "{answer}");
    assert!(!answer.contains("office-only.txt"), "the admin alone could see this, so the space can't: {answer}");
}

#[test]
fn a_write_over_someone_elses_newer_version_is_held_beside_theirs_and_the_people_in_the_space_pick() {
    let (env, addr) = start("conflict");
    let c = people(addr);
    let id = act(addr, &c.host, json!({"action": "share", "title": "Conflicts", "folder": "Spaces/c", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/c");
    std::fs::write(folder.join("order.txt"), "qty 10").unwrap();
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let (guest_cfg, root) = (person_cfg(&env, &c.ids[2]), env.cfg.data_dir.clone());
    let ctx = ToolCtx { library: lib, root_data_dir: root.clone(), person_id: c.ids[2].clone() };
    let mut shared_cfg = guest_cfg.clone();
    shared_cfg.workspace_dir = folder.clone();

    // Bob's agent reads the order; meanwhile the host changes it; Bob's agent then tries to write its own change.
    let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
    execute_tool_full(&shared_cfg, &ctx, "read_file", &json!({"path": "order.txt"})).unwrap();
    std::fs::write(folder.join("order.txt"), "qty 12 (host)").unwrap();
    let held = execute_tool_full(&shared_cfg, &ctx, "write_file", &json!({"path": "order.txt", "content": "qty 11 (bob)"})).unwrap_err();
    assert!(held.contains("held") && held.contains("NOT saved"), "{held}");
    assert_eq!(std::fs::read_to_string(folder.join("order.txt")).unwrap(), "qty 12 (host)", "nothing was overwritten");
    // After looking again, the agent can redo its change on top of the current version.
    execute_tool_full(&shared_cfg, &ctx, "read_file", &json!({"path": "order.txt"})).unwrap();
    execute_tool_full(&shared_cfg, &ctx, "write_file", &json!({"path": "order.txt", "content": "qty 13 (bob, on top)"})).unwrap();
    drop(guard);
    assert_eq!(std::fs::read_to_string(folder.join("order.txt")).unwrap(), "qty 13 (bob, on top)");

    // The held version shows beside the other one, and either can be picked.
    let s = state(addr, &c.host, &id);
    let conflict = s["conflicts"].as_array().unwrap()[0].clone();
    // "What is there now" is what is there now: Bob's agent redid its change on top after the hold.
    assert_eq!((conflict["mine_text"].as_str(), conflict["theirs_text"].as_str(), conflict["changed_since"].as_bool()), (Some("qty 11 (bob)"), Some("qty 13 (bob, on top)"), Some(true)));
    // The file was saved again after it was held (Bob's agent redid its change on top): the held version would wipe that, so it is refused.
    let late = act(addr, &c.host, json!({"action": "resolve", "space": id, "conflict": conflict["id"], "use": "mine"}));
    assert!(late.status == 400 && late.body.contains("changed again after this was held"), "{}: {}", late.status, late.body);
    assert_eq!(std::fs::read_to_string(folder.join("order.txt")).unwrap(), "qty 13 (bob, on top)", "the newer save is untouched");
    assert_eq!(act(addr, &c.host, json!({"action": "resolve", "space": id, "conflict": conflict["id"], "use": "theirs"})).status, 200, "keeping what is there is always possible");
    assert!(state(addr, &c.host, &id)["conflicts"].as_array().unwrap().is_empty());

    // When nothing was saved since, the held version can be put in place, and that pick is a change that can be put back.
    std::fs::write(folder.join("note.txt"), "v1").unwrap();
    let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
    execute_tool_full(&shared_cfg, &ctx, "read_file", &json!({"path": "note.txt"})).unwrap();
    std::fs::write(folder.join("note.txt"), "v2 (host)").unwrap();
    execute_tool_full(&shared_cfg, &ctx, "write_file", &json!({"path": "note.txt", "content": "v2 (bob)"})).unwrap_err();
    drop(guard);
    let conflict = state(addr, &c.host, &id)["conflicts"].as_array().unwrap()[0].clone();
    let pick = act(addr, &c.host, json!({"action": "resolve", "space": id, "conflict": conflict["id"], "use": "mine"}));
    assert_eq!(pick.status, 200, "{}", pick.body);
    assert_eq!(std::fs::read_to_string(folder.join("note.txt")).unwrap(), "v2 (bob)");
    assert!(state(addr, &c.host, &id)["conflicts"].as_array().unwrap().is_empty());
    assert_eq!(act(addr, &c.host, json!({"action": "revert", "space": id, "who": "Bob"})).status, 200);
}

#[test]
fn everyone_in_a_space_can_see_which_agent_is_on_which_file_and_what_it_was_asked() {
    let (env, addr) = start("doing");
    let c = people(addr);
    let id = act(addr, &c.host, json!({"action": "share", "title": "Live", "folder": "Spaces/live", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/live");
    std::fs::write(folder.join("plan.md"), "plan").unwrap();
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let (root, mut cfg) = (env.cfg.data_dir.clone(), person_cfg(&env, &c.ids[2]));
    cfg.workspace_dir = folder.clone();
    let ctx = ToolCtx { library: lib, root_data_dir: root.clone(), person_id: c.ids[2].clone() };
    let bob_doing = |viewer: &str| state(addr, viewer, &id)["members"].as_array().unwrap().iter().find(|m| m["person"] == c.ids[2].as_str()).unwrap()["doing"].clone();
    assert!(bob_doing(&c.host).is_null(), "nobody is working yet");

    let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
    ergon_rs::space_files::note_task("add the delivery line");
    execute_tool_full(&cfg, &ctx, "read_file", &json!({"path": "plan.md"})).unwrap();
    for viewer in [&c.host, &c.guest] {
        let d = bob_doing(viewer);
        assert_eq!((d["task"].as_str(), d["tool"].as_str(), d["path"].as_str()), (Some("add the delivery line"), Some("read_file"), Some("plan.md")), "{d}");
    }
    // The file as it was is served for what is being changed now, before the change is even recorded.
    let before = |path: &str| http(addr, "GET", &format!("/api/spaces/{id}/file?path={path}&before=1"), None, Some(&c.host)).json()["was"].as_str().map(str::to_string);
    assert_eq!(before("plan.md").as_deref(), Some(""), "the file was first added as it is, so nothing came before it");
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "plan.md", "content": "plan v2"})).unwrap();
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "notes.md", "content": "a new file"})).unwrap();
    let d = bob_doing(&c.host);
    assert_eq!((d["tool"].as_str(), d["path"].as_str(), d["done"].as_bool()), (Some("write_file"), Some("notes.md"), Some(false)), "{d}");
    assert_eq!((d["earlier"][0]["tool"].as_str(), d["earlier"][0]["path"].as_str()), (Some("write_file"), Some("plan.md")), "a quick step is not lost behind the next: {d}");
    assert_eq!(d["earlier"][1]["path"], "plan.md", "{d}");
    assert_eq!(before("plan.md").as_deref(), Some("plan"), "mid-run the screen can still tell what the agent added");
    assert_eq!(before("notes.md").as_deref(), Some(""), "a file that did not exist before had nothing");
    ergon_rs::space_files::note_done();
    assert_eq!(bob_doing(&c.host)["done"], true, "between two steps the agent is thinking, and the screen says so");
    drop(guard);
    assert!(bob_doing(&c.host).is_null(), "when the agent is done nobody is shown as working");
    assert_eq!(before("plan.md").as_deref(), Some("plan"), "after the run the newest change still says what it was before");
}

#[test]
fn any_change_can_be_looked_at_with_its_words_before_and_after_and_a_picture_shows_in_the_page() {
    let (env, addr) = start("history");
    let c = people(addr);
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/hist");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("plan.md"), "plan v1").unwrap();
    std::fs::write(folder.join("logo.svg"), "<svg xmlns='http://www.w3.org/2000/svg'/>").unwrap();
    let id = act(addr, &c.host, json!({"action": "share", "title": "Hist", "folder": "Spaces/hist", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let (root, mut cfg) = (env.cfg.data_dir.clone(), person_cfg(&env, &c.ids[2]));
    cfg.workspace_dir = folder.clone();
    let ctx = ToolCtx { library: lib, root_data_dir: root.clone(), person_id: c.ids[2].clone() };
    let get = |q: &str| http(addr, "GET", &format!("/api/spaces/{id}/file?{q}"), None, Some(&c.host));
    assert!(get("path=plan.md&since=1").json()["was"].is_null(), "nothing has changed a file yet, so there is nothing to compare");
    for (path, words) in [("plan.md", "plan v2"), ("notes.md", "a new file"), ("plan.md", "plan v3")] {
        let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
        execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": path, "content": words})).unwrap();
        drop(guard);
    }
    let changes: Vec<Value> = state(addr, &c.host, &id)["changes"].as_array().unwrap().clone();
    // The state lists the newest change first; these are oldest first.
    let of = |path: &str| changes.iter().rev().filter(|ch| ch["path"] == path).map(|ch| ch["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let (plan, notes) = (of("plan.md"), of("notes.md"));
    assert_eq!((plan.len(), notes.len()), (2, 1), "{changes:?}");
    let pair = |path: &str, change: &str| { let j = get(&format!("path={path}&change={change}")).json(); (j["before"].as_str().map(str::to_string), j["after"].as_str().map(str::to_string)) };
    assert_eq!(pair("plan.md", &plan[0]), (Some("plan v1".into()), Some("plan v2".into())));
    assert_eq!(pair("plan.md", &plan[1]), (Some("plan v2".into()), Some("plan v3".into())));
    assert_eq!(pair("notes.md", &notes[0]), (Some(String::new()), Some("a new file".into())), "a file the change made had nothing before");
    assert_eq!(get(&format!("path=notes.md&change={}", plan[0])).status, 404, "a change is only ever shown for the file it changed");
    assert_eq!(get("path=plan.md&change=ch-nope").status, 404);
    assert_eq!(get("path=plan.md&since=1").json()["was"], "plan v1", "everything since sharing is compared with how the file began");
    assert_eq!(get("path=notes.md&since=1").json()["was"], "", "a file made after sharing began from nothing");
    assert!(get("path=logo.svg&since=1").json()["was"].is_null(), "a file nobody changed has nothing to compare");
    let picture = get("path=logo.svg&view=1");
    assert!(picture.status == 200 && picture.body.contains("<svg"), "a picture is served to be shown in the page");

    // A picture an agent changes can be looked at as it was before and after, and Word and Excel files come as their words.
    let save = |path: &str, bytes: &[u8]| {
        let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
        let full = folder.join(path);
        ergon_rs::space_files::guard_write(&full, bytes).unwrap();
        std::fs::write(&full, bytes).unwrap();
        ergon_rs::space_files::wrote(&full, bytes);
        drop(guard);
    };
    save("logo.svg", b"<svg xmlns='http://www.w3.org/2000/svg'><title>second</title></svg>");
    save("report.docx", &ergon_rs::docs::markdown_to_docx("# Report\n\nPanels cost 900.", "Report"));
    save("report.docx", &ergon_rs::docs::markdown_to_docx("# Report\n\nPanels cost 950.", "Report"));
    save("rates.xlsx", &ergon_rs::docs::rows_to_xlsx(&[vec!["Item".into(), "Amount".into()], vec!["Cable kit".into(), "340".into()]], "Rates", "Rates"));
    let changes: Vec<Value> = state(addr, &c.host, &id)["changes"].as_array().unwrap().clone();
    let newest = |path: &str| changes.iter().find(|ch| ch["path"] == path).unwrap()["id"].as_str().unwrap().to_string();
    let logo = newest("logo.svg");
    assert!(get(&format!("path=logo.svg&change={logo}&view=1")).body.contains("second"), "the picture as that change left it");
    assert!(!get(&format!("path=logo.svg&change={logo}&view=1&side=before")).body.contains("second"), "and as it was before");
    assert_eq!(get(&format!("path=notes.md&change={}&view=1", notes[0])).status, 404, "only pictures are shown this way");
    assert!(get("path=report.docx&words=1").body.contains("Panels cost 950"), "a Word file as its words");
    let report = get(&format!("path=report.docx&change={}", newest("report.docx"))).json();
    assert!(report["before"].as_str().unwrap().contains("Panels cost 900") && report["after"].as_str().unwrap().contains("Panels cost 950"), "{report}");
    assert!(get("path=rates.xlsx&words=1").body.contains("Cable kit,340"), "a workbook as rows");
    assert_eq!(get("path=logo.svg&words=1").status, 200, "plain text of any kind is words");
}

#[test]
fn a_word_file_made_from_notes_leaves_the_word_file_and_not_the_notes() {
    let (env, addr) = start("helpers");
    let c = people(addr);
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/help");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("terms.md"), "# Terms\n\nPay in 30 days.").unwrap();
    let id = act(addr, &c.host, json!({"action": "share", "title": "Help", "folder": "Spaces/help", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let (root, mut cfg) = (env.cfg.data_dir.clone(), person_cfg(&env, &c.ids[2]));
    cfg.workspace_dir = folder.clone();
    let ctx = ToolCtx { library: lib, root_data_dir: root.clone(), person_id: c.ids[2].clone() };
    let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
    // A letter written as notes and then made into Word, and a file that was already there made into PDF.
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "letter.md", "content": "# Thank you\n\nDear Harbor Dental, thank you."})).unwrap();
    let said = execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "letter.md", "format": "docx"})).unwrap();
    assert!(said.contains("only the working copy"), "the agent is told the notes go, so it does not promise them to anyone: {said}");
    execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "letter.md", "format": "pdf"})).unwrap();
    execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "terms.md", "format": "pdf"})).unwrap();
    assert!(folder.join("letter.md").exists(), "the notes are still there while the agent works, so a second format can be made from them");
    // A PDF read back has its title as a plain first line: it must stay the title, and not be printed again under the file name.
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "warranty.md", "content": "Warranty\n\nPanels are covered for 24 months."})).unwrap();
    execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "warranty.md", "format": "pdf"})).unwrap();
    let pdf = ergon_rs::docs::pdf_to_text(std::fs::read(folder.join("warranty.pdf")).unwrap()).unwrap().0;
    assert!(!pdf.contains("warranty") && pdf.matches("Warranty").count() <= 2, "the title is the document's own and appears at the top and in the footer only: {pdf}");
    // A file the person asked for by name is theirs to keep.
    ergon_rs::space_files::note_task("save it twice: as packing.md so I can edit it, and as packing.docx to print");
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "packing.md", "content": "# Packing list\n\n- panels"})).unwrap();
    let said = execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "packing.md", "format": "docx"})).unwrap();
    assert!(!said.contains("working copy"), "{said}");
    // Written again after it was made into Word: it is a deliverable now, whatever the ask said.
    ergon_rs::space_files::note_task("make the report");
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "report.csv", "content": "a,b\n1,2"})).unwrap();
    execute_tool_full(&cfg, &ctx, "export_file", &json!({"path": "report.csv", "format": "xlsx"})).unwrap();
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "report.csv", "content": "a,b\n1,2\n"})).unwrap();
    drop(guard);
    assert!(folder.join("report.csv").exists() && folder.join("report.xlsx").exists(), "a file written again after the export stays");
    assert!(folder.join("packing.md").exists() && folder.join("packing.docx").exists(), "what the person asked to keep is kept");
    assert!(!folder.join("letter.md").exists(), "the notes the agent wrote for itself are not left in the shared folder");
    assert!(folder.join("letter.docx").exists() && folder.join("letter.pdf").exists() && folder.join("terms.pdf").exists());
    assert!(folder.join("terms.md").exists(), "a file that was there before is never removed");
    let paths: Vec<String> = state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().map(|ch| ch["path"].as_str().unwrap().to_string()).collect();
    assert!(!paths.iter().any(|p| p == "letter.md") && paths.iter().any(|p| p == "letter.docx"), "{paths:?}");
}

#[test]
fn someone_opening_the_space_mid_write_never_makes_an_agents_change_nobodys() {
    let (env, addr) = start("midwrite");
    let c = people(addr);
    let folder = person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/mid");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("old.md"), "old").unwrap();
    let id = act(addr, &c.host, json!({"action": "share", "title": "Mid", "folder": "Spaces/mid", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    assert!(http(addr, "GET", &format!("/api/spaces/{id}/file?path=old.md&before=1"), None, Some(&c.host)).json()["was"].is_null(), "a file nobody changed since sharing has nothing to mark");
    let root = env.cfg.data_dir.clone();
    let guard = RunGuard::enter(&root.join("spaces").join(&id), &id, &folder, &c.ids[2], &c.ids[1], false);
    // A save, a move and a delete, each looked at by someone opening the space at the worst moment: after the change is on
    // disk and before the agent's own hook has said so.
    let (new, from, to) = (folder.join("dock4.md"), folder.join("old.md"), folder.join("moved.md"));
    ergon_rs::space_files::guard_write(&new, b"dock 4").unwrap();
    std::fs::write(&new, "dock 4").unwrap();
    state(addr, &c.host, &id);
    ergon_rs::space_files::wrote(&new, b"dock 4");
    ergon_rs::space_files::claim(&from);
    ergon_rs::space_files::claim(&to);
    std::fs::rename(&from, &to).unwrap();
    state(addr, &c.host, &id);
    drop(guard);
    let s = state(addr, &c.host, &id);
    let changes = s["changes"].as_array().unwrap();
    for path in ["dock4.md", "moved.md"] {
        let ch = changes.iter().find(|ch| ch["path"] == path).unwrap_or_else(|| panic!("{path} not recorded: {changes:?}"));
        assert_eq!(ch["by"], c.ids[2].as_str(), "{path}: the agent's change is named as the agent's, not recorded as nobody's: {ch}");
    }
}

/// Opens the stream every window holds open and passes on each "space changed" it hears (with the space it is about).
fn listen(addr: SocketAddr, cookie: &str) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let cookie = cookie.to_string();
    let mut stream = TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    stream.write_all(format!("GET /api/runs/stream HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nAccept: text/event-stream\r\n\r\n", addr.port()).as_bytes()).unwrap();
    std::thread::spawn(move || {
        let mut event = String::new();
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            if let Some(e) = line.strip_prefix("event: ") {
                event = e.to_string();
            } else if let Some(d) = line.strip_prefix("data: ").filter(|_| event == "space_changed") {
                let _ = tx.send(serde_json::from_str::<Value>(d).map(|v| v["space"].as_str().unwrap_or("").to_string()).unwrap_or_default());
            }
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    rx
}

fn heard(rx: &std::sync::mpsc::Receiver<String>, space: &str) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(5) {
        if rx.recv_timeout(Duration::from_millis(200)).is_ok_and(|s| s == space) {
            return true;
        }
    }
    false
}

#[test]
fn people_in_a_space_hear_of_a_change_at_once_even_the_person_just_taken_out() {
    let (env, addr) = start("push");
    let c = people(addr);
    let (bob, carol) = (listen(addr, &c.guest), listen(addr, &c.host));
    let id = act(addr, &c.host, json!({"action": "share", "title": "Push", "folder": "Spaces/push", "who": "Bob", "role": "drive"})).json()["space"].as_str().unwrap().to_string();
    assert!(heard(&bob, &id), "Bob is told a folder was shared with him, without asking");
    while bob.try_recv().is_ok() {}
    // Bob's agent works: the host's open window is told as it goes, not on a timer.
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 202);
    assert!(heard(&carol, &id), "the host hears Bob's agent start and write");
    wait("the plan", || person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces/push/plan.md").is_file().then_some(()));
    // Taking Bob out tells Bob too, so his screen drops the space by itself.
    while bob.try_recv().is_ok() {}
    act(addr, &c.host, json!({"action": "invite", "space": id, "who": "Bob", "role": "none"}));
    assert!(heard(&bob, &id), "the person just removed hears of it");
}

#[test]
fn the_agents_tool_and_the_screen_do_the_same_things() {
    let (env, addr) = start("tool");
    let c = people(addr);
    let lib = Arc::new(Mutex::new(library::Library::load(&env.cfg.data_dir)));
    let tool = |who: &str, args: Value| {
        let ctx = ToolCtx { library: lib.clone(), root_data_dir: env.cfg.data_dir.clone(), person_id: who.to_string() };
        execute_tool_full(&person_cfg(&env, who), &ctx, "space", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap())
    };
    // "Share the Smith job folder with Bob so his agent can edit": one call.
    let shared = tool(&c.ids[1], json!({"action": "share", "title": "Smith job", "who": "Bob", "role": "drive"})).unwrap();
    let id = shared["space"].as_str().unwrap().to_string();
    assert_eq!(state(addr, &c.guest, &id)["space"]["you_can"], "drive", "what the agent set is what the screen shows");
    // Changing someone's access in plain words works the other way round too.
    assert_eq!(act(addr, &c.host, json!({"action": "role", "space": id, "who": "Bob", "role": "view"})).status, 200);
    assert_eq!(tool(&c.ids[2], json!({"action": "list"})).unwrap()["spaces"][0]["you_can"], "view");
    assert!(tool(&c.ids[2], json!({"action": "invite", "space": id, "who": "Alice", "role": "drive"})).is_err(), "a guest cannot hand out access");
    // Inside the space chat the space is implied.
    let by_chat = tool(&c.ids[1], json!({"action": "changes", "_thread": id})).unwrap();
    assert!(by_chat["changes"].is_array());
    // Ambiguous or unknown names are asked about, not guessed.
    assert!(tool(&c.ids[1], json!({"action": "invite", "space": id, "who": "Zed", "role": "view"})).unwrap_err().contains("nobody here is called"));
}

// ---------------------------------------------------------------------------
// A space kept on the sharer's own computer
// ---------------------------------------------------------------------------

/// A computer paired to the person and connected to the box over the real tunnel (the same machine stands in for it).
struct Pc {
    node: String,
    stop: Arc<std::sync::atomic::AtomicBool>,
    identity: ergon_rs::remote_tunnel::NodeIdentity,
    dir: PathBuf,
}

impl Pc {
    fn connect(&mut self) {
        self.stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (dir, identity, stop) = (self.dir.clone(), self.identity.clone(), self.stop.clone());
        std::thread::spawn(move || {
            let _ = ergon_rs::remote_tunnel::connect_and_serve_node_once(&dir, &identity, false, stop, ergon_rs::desktop_driver::ActiveChildTracker::new());
        });
        let node = self.node.clone();
        wait("the computer to connect", || ergon_rs::remote_tunnel::is_node_connected(&node).then_some(()));
    }

    fn switch_off(&self) {
        self.stop.store(true, Ordering::Release);
        let node = self.node.clone();
        wait("the computer to go away", || (!ergon_rs::remote_tunnel::is_node_connected(&node)).then_some(()));
    }
}

fn pair_pc(env: &Env, owner: &str) -> Pc {
    use ergon_rs::{desktop_control, records, remote_tunnel};
    let data = &env.cfg.data_dir;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let hub_url = format!("ws://{}", listener.local_addr().unwrap());
    std::mem::forget(remote_tunnel::start_standalone_tunnel_listener(listener, data.clone(), None, Arc::new(std::sync::atomic::AtomicBool::new(false))));
    let token = desktop_control::mint_pair_token(data, owner, owner, "Desk PC", None).unwrap();
    let (pkcs8, public, cert) = remote_tunnel::generate_ed25519_and_cert("Desk PC").unwrap();
    let node = desktop_control::pair_node_with_keys(data, token["token"].as_str().unwrap(), "Desk PC", std::env::consts::OS, std::env::consts::ARCH, Some("auto"), Some(&public), None).unwrap();
    let identity = remote_tunnel::NodeIdentity { node_id: node.id.clone(), owner_person_id: owner.to_string(), name: "Desk PC".into(), hub_url, hub_pubkey_hex: None, ed25519_pkcs8_hex: pkcs8, ed25519_pubkey_hex: public, device_cert_pem: cert, created_ms: records::now_millis() };
    let dir = env.root.join("pc-node");
    identity.save(&dir).unwrap();
    let mut pc = Pc { node: node.id, stop: Arc::new(std::sync::atomic::AtomicBool::new(false)), identity, dir };
    pc.connect();
    pc
}

/// A folder on the "computer" with a few files, and the space shared from it with Bob.
fn share_from_pc(env: &Env, addr: SocketAddr, c: &Crew) -> (Pc, PathBuf, String) {
    let pc = pair_pc(env, &c.ids[1]);
    let folder = env.root.join("pc-quotes");
    std::fs::create_dir_all(folder.join("Jobs")).unwrap();
    std::fs::write(folder.join("price.txt"), "price 100").unwrap();
    std::fs::write(folder.join("Jobs/a.txt"), "job a").unwrap();
    std::fs::write(folder.join(".hidden"), "not shared").unwrap();
    std::fs::File::create(folder.join("video.bin")).unwrap().set_len(11 * 1024 * 1024).unwrap(); // too big to copy
    let shared = act(addr, &c.host, json!({"action": "share", "title": "Quotes", "folder": folder.to_string_lossy(), "who": "Bob", "role": "drive"}));
    assert_eq!(shared.status, 200, "{}", shared.body);
    (pc, folder, shared.json()["space"].as_str().unwrap().to_string())
}

#[test]
fn a_folder_on_the_hosts_own_computer_is_shared_and_what_guests_do_reaches_it() {
    let (env, addr) = start("pc");
    let c = people(addr);
    let (_pc, folder, id) = share_from_pc(&env, addr, &c);
    let s = state(addr, &c.guest, &id);
    assert_eq!((s["space"]["computer"]["name"].as_str(), s["space"]["computer"]["online"].as_bool()), (Some("Desk PC"), Some(true)), "{s}");
    assert!(s["space"]["computer"]["path"].is_null(), "only the host sees where it is on their computer");
    assert_eq!((s["space"]["computer"]["folder"].as_str(), s["space"]["computer"]["left_out"][0].as_str()), (Some("pc-quotes"), Some("video.bin")), "the folder is named, and a file too big to copy is said so: {s}");
    let seen: Vec<&str> = s["files"].as_array().unwrap().iter().filter_map(|f| f["path"].as_str()).collect();
    assert_eq!(seen, ["Jobs/a.txt", "price.txt"], "visible files only, hidden ones stay on the computer");
    assert!(!person_cfg(&env, &c.ids[1]).workspace_dir.join("Spaces").exists(), "nothing was made in the host's workspace on the box");

    // Bob's agent writes a file: it lands in the real folder on the computer, named as Bob's change.
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 202);
    wait("the plan on the computer", || (std::fs::read_to_string(folder.join("plan.md")).ok()? == "load plan v1").then_some(()));
    let ch = wait("the change", || state(addr, &c.host, &id)["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "plan.md").cloned());
    assert_eq!((ch["op"].as_str(), ch["by"].as_str()), (Some("create"), Some(c.ids[2].as_str())));
    let plan_change = ch["id"].as_str().unwrap().to_string();

    // An edit made on the computer itself reaches the space on its own, as the host's change.
    std::fs::write(folder.join("price.txt"), "price 120").unwrap();
    let ch = wait("the computer's edit", || state(addr, &c.guest, &id)["changes"].as_array().unwrap().iter().find(|ch| ch["path"] == "price.txt").cloned());
    assert_eq!((ch["op"].as_str(), ch["by"].as_str()), (Some("edit"), Some(c.ids[1].as_str())), "{ch}");
    let mirror = ergon_rs::spaces::folder_of(&env.cfg.data_dir, &ergon_rs::spaces::load(&env.cfg.data_dir, &id).unwrap());
    assert_eq!(std::fs::read_to_string(mirror.join("price.txt")).unwrap(), "price 120");

    // Putting Bob's change back puts it back on the computer: the file is moved aside there, never lost.
    // Asked for by the id the tool's help names ("id"), it undoes that one change and nothing else.
    assert_eq!(act(addr, &c.host, json!({"action": "revert", "space": id, "id": plan_change})).status, 200);
    wait("the file to leave the computer's folder", || (!folder.join("plan.md").exists()).then_some(()));
    assert_eq!(std::fs::read_dir(folder.join(".ergon-removed")).unwrap().count(), 1);
    assert_eq!(std::fs::read_to_string(folder.join("price.txt")).unwrap(), "price 120", "their own edit stays");
}

#[test]
fn a_whole_drive_a_user_folder_or_a_huge_folder_is_refused_before_anything_is_copied() {
    let (env, addr) = start("pc-wide");
    let c = people(addr);
    let _pc = pair_pc(&env, &c.ids[1]);
    let spaces_before = std::fs::read_dir(env.cfg.data_dir.join("spaces")).map_or(0, |d| d.count());
    for (path, why) in [("/", "cannot be shared"), ("~", "cannot be shared"), ("/etc", "system folder")] {
        let r = act(addr, &c.host, json!({"action": "share", "folder": path}));
        assert_eq!(r.status, 400, "{path}: {}", r.body);
        assert!(r.body.contains(why), "{path}: {}", r.body);
    }
    let big = env.root.join("pc-big");
    std::fs::create_dir_all(&big).unwrap();
    std::fs::File::create(big.join("video.bin")).unwrap().set_len(201 * 1024 * 1024).unwrap();
    let r = act(addr, &c.host, json!({"action": "share", "folder": big.to_string_lossy()}));
    assert!(r.status == 400 && r.body.contains("too big to share"), "{}: {}", r.status, r.body);
    // Nothing was made on the box, not even a half-copied folder.
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(std::fs::read_dir(env.cfg.data_dir.join("spaces")).map_or(0, |d| d.count()), spaces_before);
}

#[test]
fn a_file_the_computer_keeps_read_only_cannot_be_changed_removed_moved_or_put_back_from_a_space() {
    let (env, addr) = start("pc-readonly");
    let c = people(addr);
    let pc = pair_pc(&env, &c.ids[1]);
    let folder = env.root.join("pc-signed");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("signed quote.txt"), "total 10000.00").unwrap();
    std::fs::write(folder.join("notes.txt"), "notes").unwrap();
    let mut perms = std::fs::metadata(folder.join("signed quote.txt")).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(folder.join("signed quote.txt"), perms).unwrap();
    let shared = act(addr, &c.host, json!({"action": "share", "title": "Signed", "folder": folder.to_string_lossy(), "who": "Bob", "role": "drive"}));
    assert_eq!(shared.status, 200, "{}", shared.body);
    let id = shared.json()["space"].as_str().unwrap().to_string();
    let (root, sdir) = (env.cfg.data_dir.clone(), env.cfg.data_dir.join("spaces").join(&id));
    assert_eq!(ergon_rs::space_files::read_only_files(&sdir), ["signed quote.txt"], "the computer's read-only files are noted");

    // The agent cannot change it, delete it, or move it away to make a new one in its place.
    let mirror = ergon_rs::spaces::folder_of(&root, &ergon_rs::spaces::load(&root, &id).unwrap());
    let lib = Arc::new(Mutex::new(library::Library::load(&root)));
    let ctx = ToolCtx { library: lib, root_data_dir: root.clone(), person_id: c.ids[2].clone() };
    let mut cfg = person_cfg(&env, &c.ids[2]);
    cfg.workspace_dir = mirror.clone();
    let guard = RunGuard::enter(&sdir, &id, &mirror, &c.ids[2], &c.ids[1], false);
    for (tool, args) in [("write_file", json!({"path": "signed quote.txt", "content": "total 11000.00"})), ("delete_file", json!({"path": "signed quote.txt"})), ("move_file", json!({"from": "signed quote.txt", "to": "signed quote (previous).txt"})), ("move_file", json!({"from": "notes.txt", "to": "signed quote.txt"}))] {
        let err = execute_tool_full(&cfg, &ctx, tool, &args).unwrap_err();
        assert!(err.contains("read-only"), "{tool}: {err}");
    }
    execute_tool_full(&cfg, &ctx, "write_file", &json!({"path": "notes.txt", "content": "more notes"})).unwrap();
    drop(guard);
    assert_eq!(std::fs::read_to_string(folder.join("signed quote.txt")).unwrap(), "total 10000.00");
    assert_eq!(std::fs::read_to_string(mirror.join("notes.txt")).unwrap(), "more notes", "ordinary files still save");
    drop(pc);
}

#[test]
fn a_file_changed_on_both_sides_is_held_beside_the_computers_version_and_never_overwritten() {
    let (env, addr) = start("pc-conflict");
    let c = people(addr);
    let (_pc, folder, id) = share_from_pc(&env, addr, &c);
    std::thread::sleep(Duration::from_secs(3)); // the first look at the computer has happened
    let space = ergon_rs::spaces::load(&env.cfg.data_dir, &id).unwrap();
    let mirror = ergon_rs::spaces::folder_of(&env.cfg.data_dir, &space);
    std::fs::write(folder.join("price.txt"), "price 130 (computer)").unwrap();
    std::fs::write(mirror.join("price.txt"), "price 90 (bob's agent)").unwrap();
    let said = ergon_rs::space_device::push(&env.cfg.data_dir, &space, &c.ids[2]).unwrap_err();
    assert!(said.starts_with("held:"), "{said}");
    assert_eq!(std::fs::read_to_string(folder.join("price.txt")).unwrap(), "price 130 (computer)", "the computer's version is untouched");
    assert_eq!(std::fs::read_to_string(mirror.join("price.txt")).unwrap(), "price 130 (computer)", "the copy takes the computer's version");
    let held = state(addr, &c.host, &id)["conflicts"].as_array().unwrap().clone();
    assert_eq!((held.len(), held[0]["path"].as_str(), held[0]["by"].as_str()), (1, Some("price.txt"), Some(c.ids[2].as_str())), "{held:?}");
    // The host picks the held version: it goes to the computer, over theirs, and theirs is kept as an older copy.
    let picked = act(addr, &c.host, json!({"action": "resolve", "space": id, "conflict": held[0]["id"], "use": "mine"}));
    assert_eq!(picked.status, 200, "{}", picked.body);
    wait("the held version on the computer", || (std::fs::read_to_string(folder.join("price.txt")).ok()? == "price 90 (bob's agent)").then_some(()));
}

#[test]
fn when_the_computer_is_off_the_space_can_be_read_but_nothing_is_saved_and_everyone_hears_both_ways() {
    let (env, addr) = start("pc-off");
    let c = people(addr);
    let bob = listen(addr, &c.guest);
    let (mut pc, folder, id) = share_from_pc(&env, addr, &c);
    std::thread::sleep(Duration::from_secs(3)); // the box has looked at the computer once, so it can tell when that changes
    while bob.try_recv().is_ok() {}
    pc.switch_off();
    assert!(heard(&bob, &id), "Bob is told the computer went away");
    let s = state(addr, &c.guest, &id);
    assert_eq!(s["space"]["computer"]["online"], false);
    assert_eq!(s["files"].as_array().unwrap().len(), 2, "the last copy can still be read");
    // Bob's agent is told it cannot save; nothing appears on either side; putting changes back is refused too.
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-offline").status, 202);
    let answer = wait("the answer", || state(addr, &c.host, &id)["messages"].as_array().unwrap().iter().find(|m| m["role"] == "assistant").map(|m| m["content"].as_str().unwrap_or("").to_string()));
    assert_eq!(answer, "offline");
    let mirror = ergon_rs::spaces::folder_of(&env.cfg.data_dir, &ergon_rs::spaces::load(&env.cfg.data_dir, &id).unwrap());
    assert!(!folder.join("late.md").exists() && !mirror.join("late.md").exists(), "a change that could not be saved is not kept in the copy either");
    let back = act(addr, &c.host, json!({"action": "revert", "space": id, "who": "Bob"}));
    assert_eq!(back.status, 400, "{}", back.body);
    // When it is back, everyone hears and the agent can save again.
    while bob.try_recv().is_ok() {}
    pc.connect();
    assert!(heard(&bob, &id), "Bob is told it is back");
    assert_eq!(say(addr, &c.guest, &id, "ASK:write-plan").status, 202);
    wait("the plan on the computer", || folder.join("plan.md").is_file().then_some(()));
}
