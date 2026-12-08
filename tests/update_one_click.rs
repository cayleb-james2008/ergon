//! The one-click update, end to end with the real program as a separate process: the admin sees "update
//! available", clicks once (the install route), the file is swapped, the restart route starts the new build,
//! and a new build that keeps failing is swapped back. Only GitHub is a stand-in (a local release server).
#![cfg(unix)]

use ergon_rs::update::{asset_name, sha256_hex};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU16, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// A newer version as long as this build's own, because the real program is patched in place.
fn next() -> String {
    format!("99.1{}.0", "0".repeat(VERSION.len().saturating_sub(6)))
}
/// Tests here run side by side: each gets its own copy of the program and its own port.
static NEXT_ID: AtomicU16 = AtomicU16::new(0);

/// The real program without debug info (a test build is larger than an update may be).
fn real_build() -> PathBuf {
    let p = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ergon-stripped-{}-{}", std::process::id(), NEXT_ID.fetch_add(1, Ordering::SeqCst)));
    std::fs::copy(env!("CARGO_BIN_EXE_ergon"), &p).unwrap();
    assert!(Command::new("strip").arg(&p).status().unwrap().success(), "strip is needed to shrink the test build");
    p
}

/// The real program with its version text replaced, so it is a genuine newer build of itself.
fn newer_build(real: &Path) -> Vec<u8> {
    let next = next();
    assert_eq!(VERSION.len(), next.len(), "patching needs same-length versions");
    let mut b = std::fs::read(real).unwrap();
    let (from, to) = (VERSION.as_bytes(), next.as_bytes());
    let mut i = 0;
    while i + from.len() <= b.len() {
        if &b[i..i + from.len()] == from {
            b[i..i + from.len()].copy_from_slice(to);
            i += from.len();
        } else {
            i += 1;
        }
    }
    b
}

fn release_server(payload: Vec<u8>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let name = asset_name("ergon");
    let sums = format!("{}  {name}\n", sha256_hex(&payload));
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 2048];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            let (ct, body): (&str, Vec<u8>) = if path.ends_with("/releases/latest") {
                let rel = json!({"tag_name": format!("v{}", next()), "body": "Fixes", "html_url": "https://github.com/x/y/releases/tag/v99",
                    "assets": [{"name": name, "browser_download_url": format!("http://127.0.0.1:{port}/dl/bin"), "size": payload.len()},
                               {"name": "SHA256SUMS", "browser_download_url": format!("http://127.0.0.1:{port}/dl/sums")}]});
                ("application/json", rel.to_string().into_bytes())
            } else if path == "/dl/bin" {
                ("application/octet-stream", payload.clone())
            } else if path == "/dl/sums" {
                ("text/plain", sums.clone().into_bytes())
            } else {
                let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                continue;
            };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = s.write_all(&body);
        }
    });
    port
}

fn call(port: u16, method: &str, path: &str) -> (u16, Value) {
    call_as(port, method, path, "{}", None)
}

/// A request with a body, as a signed-in person when a session cookie is given.
fn call_as(port: u16, method: &str, path: &str, body: &str, cookie: Option<&str>) -> (u16, Value) {
    let Ok(mut s) = TcpStream::connect(("127.0.0.1", port)) else { return (0, Value::Null) };
    s.set_read_timeout(Some(Duration::from_secs(240))).unwrap();
    let cookie = cookie.map(|c| format!("Cookie: ergon_session={c}\r\n")).unwrap_or_default();
    let _ = s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\n{cookie}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).to_string();
    let Some((head, body)) = text.split_once("\r\n\r\n") else { return (0, Value::Null) };
    (head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0), serde_json::from_str(body).unwrap_or(Value::Null))
}

fn wait_for(secs: u64, mut f: impl FnMut() -> bool) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    false
}

struct Proc(Child);
impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Box_ {
    dir: PathBuf,
    port: u16,
    api: u16,
    /// The AI the box talks to.
    model: String,
    /// More settings of the box.
    env: Vec<(&'static str, String)>,
}

impl Box_ {
    fn new(tag: &str, api: u16, real: &Path) -> Box_ {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("oneclick-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        std::fs::copy(real, dir.join("ergon")).unwrap();
        let port = (19300 + NEXT_ID.fetch_add(1, Ordering::SeqCst)..19900).find(|p| TcpStream::connect(("127.0.0.1", *p)).is_err()).unwrap();
        Box_ { dir, port, api, model: "http://127.0.0.1:1".into(), env: Vec::new() }
    }
    fn start(&self, extra: &[&str]) -> Proc {
        let log = std::fs::OpenOptions::new().create(true).append(true).open(self.dir.join("log.txt")).unwrap();
        let mut c = Command::new(self.dir.join("ergon"));
        c.env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.join("home"))
            .env("ERGON_NO_OPEN", "1")
            .env("ERGON_DISABLE_SCHEDULER", "1")
            .env("ERGON_MODEL_BASE_URL", &self.model)
            .env("ERGON_ALLOW_TEST_CRASH", "1")
            .env("ERGON_UPDATE_MODE", "notify")
            .env("ERGON_UPDATE_API", format!("http://127.0.0.1:{}", self.api))
            .env("ERGON_UPDATE_REPO", "test/release")
            .env("ERGON_UPDATE_ALLOW_UNSIGNED", "1")
            .env("ERGON_UPDATE_DEV", "1")
            .envs(self.env.iter().map(|(k, v)| (*k, v)))
            .args(["--no-open", "--port", &self.port.to_string(), "--data"])
            .arg(self.dir.join("data"))
            .args(extra)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        for _ in 0..40 {
            match c.spawn() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(Duration::from_millis(25)),
                r => return Proc(r.unwrap()),
            }
        }
        Proc(c.spawn().unwrap())
    }
    fn record(&self) -> Value {
        serde_json::from_slice(&std::fs::read(self.dir.join("ergon.update.json")).unwrap_or_default()).unwrap_or(Value::Null)
    }
    fn log(&self) -> String {
        std::fs::read_to_string(self.dir.join("log.txt")).unwrap_or_default()
    }
}

#[test]
fn one_click_update_swaps_restarts_into_the_new_build_confirms_it_and_a_failing_build_is_swapped_back() {
    let real = real_build();
    let new = newer_build(&real);
    let original = std::fs::read(&real).unwrap();
    let b = Box_::new("chain", release_server(new.clone()), &real);
    let first = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/update").0 == 200), "never listened:\n{}", b.log());

    // The admin sees that an update is available...
    let (st, seen) = call(b.port, "POST", "/api/update/check");
    assert_eq!(st, 200, "{seen}");
    assert_eq!((seen["available"].clone(), seen["latest"].clone()), (json!(true), json!(next())), "{seen}");
    // ...and clicks once.
    let (st, done) = call(b.port, "POST", "/api/update/install");
    assert_eq!(st, 200, "{done}");
    assert_eq!(done["installed"], json!(next()));
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), new, "the file was swapped");
    assert_eq!(std::fs::read(b.dir.join("ergon.prev")).unwrap(), original, "the old build is kept beside it");
    assert_eq!(b.record()["trial"]["version"], json!(next()));
    // Still serving the old build until the restart.
    assert_eq!(call(b.port, "GET", "/api/update").0, 200);

    // The restart starts the new build in the same process; it answers and confirms itself.
    assert_eq!(call(b.port, "POST", "/api/update/restart").1["restarting"], json!(true));
    assert!(wait_for(60, || call(b.port, "GET", "/api/update").1["current"] == json!(next())), "new build never answered:\n{}", b.log());
    assert!(wait_for(90, || b.record()["trial"].is_null()), "never confirmed: {}\n{}", b.record(), b.log());
    assert_eq!(b.record()["undone"], Value::Null);
    drop(first);

    // A build that keeps failing is swapped back to the one kept beside it, and that one serves again.
    // (Stopped, then started the way a service manager would, twice with the fault switched on.)
    let b2 = Box_::new("rollback", release_server(new.clone()), &real);
    let mut old = b2.start(&[]);
    assert!(wait_for(30, || call(b2.port, "GET", "/api/update").0 == 200), "{}", b2.log());
    assert_eq!(call(b2.port, "POST", "/api/update/check").1["available"], json!(true));
    assert_eq!(call(b2.port, "POST", "/api/update/install").0, 200);
    let _ = old.0.kill();
    let _ = old.0.wait();
    assert!(!b2.start(&["--test-crash"]).0.wait().unwrap().success());
    assert_eq!(std::fs::read(b2.dir.join("ergon")).unwrap(), new, "one failed start is not yet enough");
    let _back = b2.start(&[]);
    assert!(wait_for(60, || std::fs::read(b2.dir.join("ergon")).map(|f| f == original).unwrap_or(false)), "never swapped back:\n{}", b2.log());
    assert!(wait_for(60, || call(b2.port, "GET", "/api/update").0 == 200), "the old build does not serve:\n{}", b2.log());
    assert_eq!(b2.record()["undone"], json!(next()), "{}", b2.record());
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
    let _ = std::fs::remove_dir_all(&b2.dir);
}


// ------------------------------------------------ trying a new version on the company's own recent work

/// (vendor, the total, a wrong total): what "Total <vendor> for me" is worth.
const TOTALS: [(&str, &str, &str); 4] = [("Acme", "449.99", "449.89"), ("Bolt", "199.50", "199.40"), ("Cedar", "500.25", "500.15"), ("Dana", "1250.00", "1249.90")];

const GOOD: u8 = 0;
/// The same AI with a planted fault: every total is a dime off.
const WRONG: u8 = 1;
/// Hangs up on every request.
const DOWN: u8 = 2;
/// The same answers, but four more saves of the file before it says so: three times the steps.
const CHATTY: u8 = 3;
/// One more save of the file than needed: a bit more, not clearly more.
const A_BIT_MORE: u8 = 4;

/// An AI that does "Total <vendor> for me": it writes <vendor>.csv, then says the total. `mode` can be changed later.
fn totals_model(mode: u8) -> (u16, Arc<AtomicU8>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let mode = Arc::new(AtomicU8::new(mode));
    let seen = mode.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mode = seen.clone();
            std::thread::spawn(move || {
                if mode.load(Ordering::SeqCst) == DOWN {
                    return;
                }
                let now = mode.load(Ordering::SeqCst);
                let (bad, extra) = (now == WRONG, match now { CHATTY => 4, A_BIT_MORE => 1, _ => 0 });
                let mut reader = std::io::BufReader::new(stream);
                let (mut len, mut line) = (0usize, String::new());
                while std::io::BufRead::read_line(&mut reader, &mut line).is_ok() {
                    let t = line.trim().to_lowercase();
                    if t.is_empty() {
                        break;
                    }
                    if let Some(v) = t.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0u8; len];
                let _ = reader.read_exact(&mut body);
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let users: Vec<String> = req["messages"].as_array().into_iter().flatten().filter(|m| m["role"] == "user").map(|m| m["content"].as_str().unwrap_or("").to_string()).collect();
                let task = users.iter().rev().find(|u| !u.starts_with("Tool result")).cloned().unwrap_or_default();
                let (name, good, wrong) = TOTALS.iter().find(|v| task.contains(v.0)).copied().unwrap_or(("Nobody", "0", "0"));
                let total = if bad { wrong } else { good };
                // The opening folder look the agent is shown first is not a result of the work.
                let results: Vec<&String> = users.iter().filter(|u| u.starts_with("Tool result") && !u.starts_with("Tool result for list_dir")).collect();
                let reply = if users.last().is_some_and(|u| u.starts_with("Tool result") && !u.starts_with("Tool result for list_dir")) && results.len() > extra {
                    json!({"done": true, "summary": format!("Saved {name}.csv. {name} owes ${total}.")})
                } else if task.contains("Update Ergon") {
                    json!({"tool": "request_it_change", "args": {"kind": "update"}})
                } else {
                    json!({"tool": "write_file", "args": {"path": format!("{name}.csv"), "content": format!("total,{total}\n")}})
                };
                let payload = json!({"choices": [{"message": {"role": "assistant", "content": reply.to_string()}}]}).to_string();
                let _ = reader.into_inner().write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).as_bytes());
            });
        }
    });
    (port, mode)
}

/// The program as a new version: the real one, with `setup` run first (shell lines) and the same arguments after.
fn wrapped(real: &Path, setup: &str) -> Vec<u8> {
    format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo ergon {}; exit 0; fi\n{setup}\nexec {} \"$@\"\n", next(), real.display()).into_bytes()
}

/// A box with an admin and an employee who have each done two tasks with the good AI. Returns the admin's session.
fn company_with_history(b: &Box_) -> String {
    let (st, setup) = call_as(b.port, "POST", "/api/auth/setup", r#"{"username":"admin","password":"Passw0rd-Test-2026!","display_name":"Ada","email":"ada@example.test"}"#, None);
    assert_eq!(st, 201, "{setup}");
    let admin = setup["token"].as_str().unwrap().to_string();
    let (st, made) = call_as(b.port, "POST", "/api/auth/users", r#"{"username":"erin","password":"Passw0rd-Test-2027!","role":"office","display_name":"Erin","email":"erin@example.test"}"#, Some(&admin));
    assert!(st == 200 || st == 201, "{made}");
    let (st, login) = call_as(b.port, "POST", "/api/auth/login", r#"{"username":"erin","password":"Passw0rd-Test-2027!"}"#, None);
    assert_eq!(st, 200, "{login}");
    let erin = login["token"].as_str().unwrap().to_string();
    for (who, vendor) in [(&admin, "Acme"), (&admin, "Bolt"), (&erin, "Cedar"), (&erin, "Dana")] {
        let (st, done) = call_as(b.port, "POST", "/api/chat", &json!({"thread_id": "main", "message": format!("Total {vendor} for me")}).to_string(), Some(who));
        assert_eq!(st, 200, "{done}");
        assert!(done["messages"].to_string().contains(&format!("{vendor} owes")), "{done}");
    }
    admin
}

#[test]
fn a_new_version_that_makes_recent_work_worse_is_held_back_and_a_clean_one_is_installed() {
    let real = real_build();
    let ((good, _), (bad, _)) = (totals_model(GOOD), totals_model(WRONG));
    // The planted regression: the same program, its AI giving totals a dime off.
    let regressed = wrapped(&real, &format!("export ERGON_MODEL_BASE_URL=http://127.0.0.1:{bad}"));
    let mut b = Box_::new("held", release_server(regressed), &real);
    b.model = format!("http://127.0.0.1:{good}");
    let _box = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/health").0 == 200), "never listened:\n{}", b.log());
    let admin = company_with_history(&b);
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    assert_eq!(call_as(b.port, "POST", "/api/update/check", "{}", Some(&admin)).1["available"], json!(true));

    let (st, held) = call_as(b.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 409, "{held}\n{}", b.log());
    let line = held["error"].as_str().unwrap().to_string();
    assert!(line.starts_with("4 of 4 recent tasks got worse: ") && line.ends_with(&format!("Version {} was not installed.", next())), "{line}");
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "nothing was swapped");
    assert!(!b.dir.join("ergon.new").exists() && !b.dir.join("data/update-check").exists(), "nothing is left behind");
    let (_, page) = call_as(b.port, "GET", "/api/update", "{}", Some(&admin));
    assert_eq!((page["held"]["line"].as_str(), page["checking"].is_null(), page["can_apply"].clone()), (Some(line.as_str()), true, json!(true)), "{page}");
    // The weekly page and the team hear of it with counts and reasons, never a task.
    let (_, report) = call_as(b.port, "GET", "/api/improve/report", "{}", Some(&admin));
    assert!(report["text"].as_str().unwrap().contains(&format!("Held back before installing: version {} was not installed because 4 of 4 recent tasks got worse (different figures 4)", next())), "{report}");
    let (_, tickets) = call_as(b.port, "GET", "/api/support/tickets", "{}", Some(&admin));
    assert!(tickets.to_string().contains(&format!("Version {} made 4 of 4 recent tasks worse", next())) && !tickets.to_string().contains("Acme"), "{tickets}");

    // An administrator can still choose it, by asking in plain words (the agent files this same request): a checklist
    // that says why it was held waits for a yes, and nothing is swapped before it.
    let (st, asked) = call_as(b.port, "POST", "/api/management/it/changes", r#"{"kind":"update"}"#, Some(&admin));
    assert_eq!(st, 200, "{asked}");
    assert!(asked["steps"].to_string().contains(&line), "{asked}");
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "asking alone swaps nothing");
    let id = asked["decision_id"].as_str().unwrap();
    let (st, done) = call_as(b.port, "POST", &format!("/api/decisions/{id}/approve"), "{}", Some(&admin));
    assert_eq!(st, 200, "{done}");
    assert!(done.to_string().contains(&format!("Installed version {}", next())), "{done}");
    assert_ne!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "swapped");
    assert!(call_as(b.port, "GET", "/api/update", "{}", Some(&admin)).1["held"].is_null());
    let (_, again) = call_as(b.port, "POST", "/api/management/it/changes", r#"{"kind":"update"}"#, Some(&admin));
    assert_eq!(again["summary"], "Update Ergon to the newest version", "nothing is held any more, so asking is the plain update: {again}");

    // A clean new build is tried the same way and installs.
    let clean = newer_build(&real);
    let mut c = Box_::new("clean", release_server(clean.clone()), &real);
    c.model = format!("http://127.0.0.1:{good}");
    let _clean_box = c.start(&[]);
    assert!(wait_for(30, || call(c.port, "GET", "/api/health").0 == 200), "{}", c.log());
    let admin = company_with_history(&c);
    assert_eq!(call_as(c.port, "POST", "/api/update/check", "{}", Some(&admin)).1["available"], json!(true));
    let (st, done) = call_as(c.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 200, "{done}\n{}", c.log());
    assert_eq!((done["installed"].clone(), done["tried"].as_str()), (json!(next()), Some("Tried on 4 of your recent tasks: none got worse.")), "{done}");
    assert_eq!(std::fs::read(c.dir.join("ergon")).unwrap(), clean);
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
    let _ = std::fs::remove_dir_all(&c.dir);
}

/// A box with history, a new version made by `setup` (shell lines run before the real program), and the AI's mode.
fn box_with_history(tag: &str, real: &Path, setup: &str, env: Vec<(&'static str, String)>) -> (Box_, Proc, String, Arc<AtomicU8>) {
    let (good, mode) = totals_model(GOOD);
    let mut b = Box_::new(tag, release_server(wrapped(real, setup)), real);
    b.model = format!("http://127.0.0.1:{good}");
    b.env = env;
    let p = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/health").0 == 200), "never listened:\n{}", b.log());
    let admin = company_with_history(&b);
    assert_eq!(call_as(b.port, "POST", "/api/update/check", "{}", Some(&admin)).1["available"], json!(true));
    (b, p, admin, mode)
}

#[test]
fn an_admin_can_just_ask_to_update_ergon_and_the_new_version_is_tried_before_it_installs() {
    let real = real_build();
    let (b, _box, admin, _) = box_with_history("ask", &real, "", vec![]);
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    // One kept mistake (docs/SELF-IMPROVEMENT.md): it is tried on the new version as well, and counted.
    let improve = b.dir.join("data/company/improve");
    std::fs::create_dir_all(&improve).unwrap();
    std::fs::write(improve.join("mistakes.json"), json!({"m1": {"id": "m1", "kind": "gave_up", "target": "chat", "what": "ended without an answer", "request": "Total Acme for me", "tools": [], "checks": [{"type": "no_give_up"}, {"type": "output_contains", "value": "Acme owes"}], "n": 2, "first": 1, "last": 2}}).to_string()).unwrap();
    let (st, asked) = call_as(b.port, "POST", "/api/management/it/changes", r#"{"kind":"update"}"#, Some(&admin));
    assert_eq!(st, 200, "{asked}");
    assert!(asked["steps"].to_string().contains("Try the newest version on a copy"), "{asked}");
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "asking alone changes nothing");
    let id = asked["decision_id"].as_str().unwrap();
    let t = Instant::now();
    let (st, done) = call_as(b.port, "POST", &format!("/api/decisions/{id}/approve"), "{}", Some(&admin));
    assert_eq!(st, 200, "{done}");
    assert!(done.to_string().contains(&format!("Trying version {}", next())) && t.elapsed() < Duration::from_secs(20), "the yes comes back at once: {done}");
    // The try runs on its own; when it is clean the new version is in place and the page says what it was tried on.
    assert!(wait_for(120, || std::fs::read(b.dir.join("ergon")).unwrap() != original), "never installed:\n{}", b.log());
    let (_, page) = call_as(b.port, "GET", "/api/update", "{}", Some(&admin));
    assert_eq!(page["tried"].as_str(), Some("Tried on 5 of your recent tasks: none got worse."), "4 recent tasks and the kept mistake: {page}");
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[test]
fn a_version_that_gets_the_same_answers_in_far_more_steps_is_held_back_and_a_bit_more_is_not() {
    let real = real_build();
    let (good, _) = totals_model(GOOD);
    // The same answers, three times the steps: nothing a person reads is wrong, but it costs and takes far more.
    let (chatty, _) = totals_model(CHATTY);
    let mut b = Box_::new("costly", release_server(wrapped(&real, &format!("export ERGON_MODEL_BASE_URL=http://127.0.0.1:{chatty}"))), &real);
    b.model = format!("http://127.0.0.1:{good}");
    let _box = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/health").0 == 200), "never listened:\n{}", b.log());
    let admin = company_with_history(&b);
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    let (st, held) = call_as(b.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 409, "{held}\n{}", b.log());
    assert_eq!(held["error"], format!("Tried on 4 of your recent tasks: the answers held up, but the new version needed about 3.0× as many steps as the one you run now on the same tasks. Version {} was not installed.", next()));
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "nothing was swapped");
    let (_, report) = call_as(b.port, "GET", "/api/improve/report", "{}", Some(&admin));
    assert!(report["text"].as_str().unwrap().contains(&format!("Held back before installing: version {} was not installed because it needed about 3.0× as many steps as the running version on the same 4 recent tasks", next())), "{report}");
    let (_, tickets) = call_as(b.port, "GET", "/api/support/tickets", "{}", Some(&admin));
    assert!(tickets.to_string().contains(&format!("Version {} costs clearly more than the running version", next())) && !tickets.to_string().contains("Acme"), "{tickets}");

    // One step more on every task is within the noise of a real AI: it installs, and the page still shows the numbers.
    let (more, _) = totals_model(A_BIT_MORE);
    let mut c = Box_::new("abitmore", release_server(wrapped(&real, &format!("export ERGON_MODEL_BASE_URL=http://127.0.0.1:{more}"))), &real);
    c.model = format!("http://127.0.0.1:{good}");
    let _c_box = c.start(&[]);
    assert!(wait_for(30, || call(c.port, "GET", "/api/health").0 == 200), "{}", c.log());
    let admin = company_with_history(&c);
    let (st, done) = call_as(c.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 200, "{done}\n{}", c.log());
    assert_eq!(done["tried"], "Tried on 4 of your recent tasks: none got worse.");
    let (_, page) = call_as(c.port, "GET", "/api/update", "{}", Some(&admin));
    assert_eq!((page["trial"]["cost"]["pairs"].clone(), page["trial"]["cost"]["steps"].as_f64()), (json!(4), Some(1.5)), "{page}");
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
    let _ = std::fs::remove_dir_all(&c.dir);
}

#[test]
fn asking_for_the_update_in_a_chat_is_answered_in_that_chat_when_the_try_is_over() {
    let real = real_build();
    let (b, _box, admin, _) = box_with_history("chatask", &real, "", vec![]);
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    let (st, said) = call_as(b.port, "POST", "/api/chat", &json!({"thread_id": "main", "message": "Please Update Ergon"}).to_string(), Some(&admin));
    assert_eq!(st, 200, "{said}");
    let (_, all) = call_as(b.port, "GET", "/api/decisions", "{}", Some(&admin));
    let card = all["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap_or_else(|| panic!("no card was asked: {said}\n{all}")).clone();
    let (st, approved) = call_as(b.port, "POST", &format!("/api/decisions/{}/approve", card["id"].as_str().unwrap()), "{}", Some(&admin));
    assert_eq!(st, 200, "{approved}");
    // The try takes a few minutes in real life; the person who asked hears how it went right where they asked.
    let told = |text: &str| call_as(b.port, "GET", "/api/threads/main", "{}", Some(&admin)).1.to_string().contains(text);
    assert!(wait_for(120, || told(&format!("tried version {} on a copy of your recent work and none of it got worse", next()))), "no answer in the chat:\n{}", b.log());
    // The running build is started on a copy to compare what the tasks cost; that must not remove the staged file.
    assert_ne!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "installed");
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[test]
fn a_one_pc_install_with_no_accounts_can_ask_for_the_update_too() {
    let real = real_build();
    let (good, _) = totals_model(GOOD);
    let mut b = Box_::new("onepc", release_server(wrapped(&real, "")), &real);
    b.model = format!("http://127.0.0.1:{good}");
    let _box = b.start(&[]);
    assert!(wait_for(30, || call(b.port, "GET", "/api/health").0 == 200), "never listened:\n{}", b.log());
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    // No accounts: the person at the PC just chats.
    for vendor in ["Acme", "Bolt", "Cedar", "Dana"] {
        let (st, done) = call_as(b.port, "POST", "/api/chat", &json!({"thread_id": "main", "message": format!("Total {vendor} for me")}).to_string(), None);
        assert_eq!(st, 200, "{done}");
    }
    let (_, said) = call_as(b.port, "POST", "/api/chat", &json!({"thread_id": "main", "message": "Please Update Ergon"}).to_string(), None);
    let (_, all) = call_as(b.port, "GET", "/api/decisions", "{}", None);
    let card = all["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap_or_else(|| panic!("no card was asked: {said}\n{all}")).clone();
    let (st, approved) = call_as(b.port, "POST", &format!("/api/decisions/{}/approve", card["id"].as_str().unwrap()), "{}", None);
    assert_eq!(st, 200, "{approved}");
    assert!(approved["outcome"].as_str().unwrap().starts_with("Started."), "nothing is done yet, so it does not say so: {approved}");
    let told = |text: &str| call_as(b.port, "GET", "/api/threads/main", "{}", None).1.to_string().contains(text);
    assert!(wait_for(120, || told(&format!("tried version {} on a copy of your recent work and none of it got worse, so it is installed. It starts when Ergon is next restarted", next()))), "no answer in the chat:\n{}", b.log());
    assert_ne!(std::fs::read(b.dir.join("ergon")).unwrap(), original, "installed");
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[test]
fn the_copy_a_version_is_tried_on_gets_the_ai_and_nothing_else_of_the_boxs_settings() {
    let real = real_build();
    let seen = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("replica-env-{}-{}", std::process::id(), NEXT_ID.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_file(&seen);
    let setup = format!("env | sort >> {0}; ls -A \"$7\" >> {0}", seen.display());
    let env = vec![("ERGON_MAIL_SEND", "on".to_string()), ("ERGON_SECRET_KEY", "the-boxs-vault-key".to_string()), ("ERGON_SUPPORT_HUB_URL", "http://127.0.0.1:1".to_string()), ("ERGON_JSON_MODE", "chat".to_string())];
    let (b, _box, admin, _) = box_with_history("copyenv", &real, &setup, env);
    let (st, done) = call_as(b.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 200, "{done}\n{}", b.log());
    let seen_text = std::fs::read_to_string(&seen).unwrap();
    for kept in ["ERGON_REPLAY_COPY=1", "ERGON_NO_OPEN=1", &format!("ERGON_MODEL_BASE_URL={}", b.model), "ERGON_JSON_MODE=chat"] {
        assert!(seen_text.lines().any(|l| l == kept), "the copy should have {kept}:\n{seen_text}");
    }
    for gone in ["ERGON_MAIL_SEND", "ERGON_SECRET_KEY", "ERGON_SUPPORT_HUB_URL", "ERGON_UPDATE_", "ERGON_DISABLE_SCHEDULER", "ERGON_ALLOW_TEST_CRASH"] {
        assert!(!seen_text.contains(gone), "the copy must not inherit {gone}:\n{seen_text}");
    }
    assert!(seen_text.lines().any(|l| l == "people.json") && !seen_text.contains(".vault.key"), "the copy holds the company's data, never the box's vault key:\n{seen_text}");
    let _ = std::fs::remove_file(&seen);
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
}

#[test]
fn a_version_is_held_when_the_ai_is_down_or_when_it_cannot_start_on_a_copy() {
    let real = real_build();
    // The AI hangs up: nothing can be tried, on either version, so nothing is said about the new one, and it waits.
    let (b, _box, admin, mode) = box_with_history("aidown", &real, "", Vec::new());
    mode.store(DOWN, Ordering::SeqCst);
    let original = std::fs::read(b.dir.join("ergon")).unwrap();
    let (st, held) = call_as(b.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 409, "{held}");
    let line = held["error"].as_str().unwrap();
    assert!(line.starts_with(&format!("Version {} was not installed: it could not be tried on your recent work (none of your recent tasks could be run on a copy, so the AI may not be reachable)", next())), "{line}");
    assert_eq!(std::fs::read(b.dir.join("ergon")).unwrap(), original);
    // When the AI is back, the same click tries again and installs.
    mode.store(GOOD, Ordering::SeqCst);
    assert_eq!(call_as(b.port, "POST", "/api/update/install", "{}", Some(&admin)).0, 200, "{}", b.log());

    // A version that stops as soon as it starts on a copy of the company's data is held at once.
    let (c, _clean_box, admin, _) = box_with_history("nostart", &real, "case \"$*\" in *--data*) exit 3;; esac", Vec::new());
    let t = std::time::Instant::now();
    let (st, held) = call_as(c.port, "POST", "/api/update/install", "{}", Some(&admin));
    assert_eq!(st, 409, "{held}");
    assert!(held["error"].as_str().unwrap().contains("the version did not start on a copy of your data"), "{held}");
    assert!(t.elapsed() < Duration::from_secs(60), "a version that exits is not waited for");
    let _ = std::fs::remove_file(&real);
    let _ = std::fs::remove_dir_all(&b.dir);
    let _ = std::fs::remove_dir_all(&c.dir);
}
