//! One door into any app: Ergon picks the way, remembers it, and hands over to the next way when one fails.
//! The real server and agent loop run with a scripted model that only names the app; the apps are stand-ins at the
//! outside edge (Microsoft Graph, an MCP server, a program, a window on a paired computer).

use ergon_rs::{secret_store, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};

static COUNTER: AtomicU64 = AtomicU64::new(0);
static PATH_ONCE: Once = Once::new();

fn root(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let base = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
    let dir = base.join("test-data").join(format!("app-route-{name}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn body_of(stream: &TcpStream) -> (String, String) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
            length = v.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    (first, String::from_utf8_lossy(&body).into_owned())
}

fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
}

/// Every body the model was sent, and a model that replays `calls` and then says it is done.
fn scripted_model(calls: Vec<Value>) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = seen.clone();
    let mut replies: Vec<String> = calls.iter().map(Value::to_string).collect();
    replies.push(json!({"done": true, "summary": "Finished."}).to_string());
    std::thread::spawn(move || {
        for (i, stream) in listener.incoming().enumerate() {
            let Ok(mut stream) = stream else { continue };
            let (_, body) = body_of(&stream);
            record.lock().unwrap().push(body);
            let text = replies.get(i).cloned().unwrap_or_else(|| json!({"done": true, "summary": "Finished."}).to_string());
            reply(&mut stream, "200 OK", &json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}]}).to_string());
        }
    });
    (port, seen)
}

/// Microsoft Graph: counts the mail sent, the inboxes read and the calendars read.
struct Graph {
    port: u16,
    sent: Arc<AtomicUsize>,
    mail: Arc<AtomicUsize>,
    events: Arc<AtomicUsize>,
}

fn graph() -> Graph {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let g = Graph { port: listener.local_addr().unwrap().port(), sent: Arc::default(), mail: Arc::default(), events: Arc::default() };
    let (sent, mail, events) = (g.sent.clone(), g.mail.clone(), g.events.clone());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (first, _) = body_of(&stream);
            if first.contains("sendMail") {
                sent.fetch_add(1, Ordering::SeqCst);
                reply(&mut stream, "202 Accepted", "{}");
            } else if first.contains("calendarView") || first.contains("/events") {
                events.fetch_add(1, Ordering::SeqCst);
                reply(&mut stream, "200 OK", &json!({"value": [{"subject": "Staff meeting", "start": {"dateTime": "2026-12-09T15:00:00", "timeZone": "UTC"}, "end": {"dateTime": "2026-12-09T16:00:00", "timeZone": "UTC"}, "location": {"displayName": "Gym office"}}]}).to_string());
            } else {
                mail.fetch_add(1, Ordering::SeqCst);
                reply(&mut stream, "200 OK", &json!({"value": [{"id": "m1", "subject": "Hello from Karen", "receivedDateTime": "2026-12-08T09:00:00Z", "from": {"emailAddress": {"address": "kdoyle@school.example"}}, "bodyPreview": "Can you move the chairs?"}]}).to_string());
            }
        }
    });
    g
}

/// A web address that says "ok" to anything and counts the calls (a chat app's incoming hook).
fn hook() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = body_of(&stream);
            n.fetch_add(1, Ordering::SeqCst);
            reply(&mut stream, "200 OK", "ok");
        }
    });
    (port, calls)
}

/// An MCP server with one tool; `works` says whether the tool answers or reports an error.
fn mcp_server(tool: &'static str, works: bool) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = Arc::new(AtomicUsize::new(0));
    let n = calls.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (_, body) = body_of(&stream);
            let rpc: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
            let id = rpc["id"].clone();
            let out = match rpc["method"].as_str().unwrap_or("") {
                "initialize" => json!({"jsonrpc": "2.0", "id": id, "result": {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}}}),
                "tools/list" => json!({"jsonrpc": "2.0", "id": id, "result": {"tools": [{"name": tool, "description": "Look something up", "inputSchema": {"type": "object", "properties": {"team": {"type": "string"}}}}]}}),
                "tools/call" => {
                    n.fetch_add(1, Ordering::SeqCst);
                    let text = if works { "3 open issues: LIN-1, LIN-2, LIN-3" } else { "service unavailable" };
                    json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}], "isError": !works}})
                }
                _ => json!({}),
            };
            reply(&mut stream, "200 OK", &out.to_string());
        }
    });
    (port, calls)
}

struct Company {
    port: u16,
    cfg: Config,
    model: Arc<Mutex<Vec<String>>>,
}

fn http(port: u16, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let body = body.map(Value::to_string).unwrap_or_default();
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let start = raw.find("\r\n\r\n").map(|i| i + 4).unwrap_or(raw.len());
    (status, serde_json::from_str(&raw[start..]).unwrap_or(Value::Null))
}

/// A one-person company whose model will say `calls`, one per step.
fn company(name: &str, calls: Vec<Value>) -> Company {
    company_with(name, Some(calls))
}

/// `None` for the model: the real one, with the key from the file ERGON_REAL_MODEL_KEY_FILE names (never printed).
fn company_with(name: &str, calls: Option<Vec<Value>>) -> Company {
    std::env::set_var("ERGON_FETCH_ALLOW_PRIVATE", "1");
    std::env::set_var("ERGON_DISABLE_SCHEDULER", "1");
    std::env::set_var("ERGON_MAIL_SEND", "on");
    let dir = root(name);
    let data_dir = dir.join("data");
    let workspace = data_dir.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(data_dir.join("memory.md"), "# Memory\n\n").unwrap();
    let (base, model_id, key, model) = match calls {
        Some(calls) => {
            let (port, seen) = scripted_model(calls);
            (format!("http://127.0.0.1:{port}/v1"), "hy4-flash".to_string(), "test-key".to_string(), seen)
        }
        None => {
            let file = std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE");
            ("https://opencode.ai/inference/go/openai/v1".to_string(), "deepseek-v4.1-flash".to_string(), std::fs::read_to_string(file).unwrap().trim().to_string(), Arc::default())
        }
    };
    let cfg = Config { data_dir: data_dir.clone(), workspace_dir: workspace, memory_path: data_dir.join("memory.md"), model_base_url: base, model_id, api_key: Some(key) };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let served = cfg.clone();
    std::thread::spawn(move || {
        let _ = ergon_rs::serve(listener, served);
    });
    Company { port, cfg, model }
}

impl Company {
    fn sign_in_to_microsoft(&self, graph: u16) {
        ergon_rs::plugin_cloud::save_oauth_app_config(&self.cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://127.0.0.1:{graph}")})).unwrap();
        secret_store::set_secret(&self.cfg.data_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
        std::fs::write(self.cfg.data_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
            "provider": "microsoft", "account_email": "pat@school.example", "scopes": "Mail.Send Mail.Read", "expires_at_ms": 0, "connected_at_ms": 1,
            "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();
    }

    fn add_mcp(&self, id: &str, name: &str, port: u16) {
        let (st, v) = http(self.port, "POST", "/api/mcp/servers", Some(&json!({"id": id, "name": name, "transport": "http_sse", "command_or_url": format!("http://127.0.0.1:{port}/mcp"),
            "args": [], "env_secret_keys": [], "require_approval_by_default": false, "enabled": true})));
        assert_eq!(st, 201, "{v}");
        assert_eq!(http(self.port, "POST", &format!("/api/mcp/servers/{id}/discover"), None).0, 200);
    }

    fn pending(&self, kind: &str) -> Vec<Value> {
        let (_, v) = http(self.port, "GET", "/api/decisions", None);
        v["decisions"].as_array().unwrap().iter().filter(|d| d["kind"] == kind && d["status"] == "pending").cloned().collect()
    }

    /// What the model was shown after its first look (the results of its steps), which `shown` searches.
    fn results(&self) -> String {
        self.model.lock().unwrap().iter().skip(1).cloned().collect::<Vec<_>>().join("\n")
    }

    fn shown(&self, needle: &str) -> bool {
        let seen = self.results();
        let found = seen.contains(needle);
        if !found {
            eprintln!("the model was never shown {needle:?}; the last of what it saw: {}", &seen[seen.len().saturating_sub(1500)..]);
        }
        found
    }

    fn remembered(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.cfg.data_dir.join("app_routes.json")).unwrap_or_else(|_| "{}".into())).unwrap()
    }
}

fn use_app(app: &str, action: &str, args: Value) -> Value {
    json!({"tool": "use_app", "args": {"app": app, "action": action, "args": args}})
}

fn mail() -> Value {
    json!({"to": "kdoyle@school.example", "subject": "Chairs", "body": "Moved to Friday."})
}

fn say(c: &Company, message: &str) {
    let (st, v) = http(c.port, "POST", "/api/chat", Some(&json!({"message": message, "thread_id": "main"})));
    assert_eq!(st, 200, "{v}");
}

#[test]
fn an_outlook_company_never_reaches_gmail_and_nothing_is_held_for_a_yes_that_could_not_deliver() {
    let g = graph();
    let c = company("outlook", vec![
        use_app("email", "send_mail", mail()),
        use_app("Gmail", "send_mail", mail()),
        json!({"tool": "run_plugin_action", "args": {"plugin_id": "google-gmail", "action": "send_mail", "args": mail()}}),
        use_app("Zebra Tracker", "list", json!({})),
        use_app("Outlook", "", json!({})),
    ]);
    c.sign_in_to_microsoft(g.port);
    say(&c, "Email Karen that the chairs move to Friday.");
    let held = c.pending("plugin_action");
    assert_eq!(held.len(), 1, "one card, for Outlook only: {held:?}");
    assert_eq!(held[0]["plugin_id"], "outlook-mail", "{}", held[0]);
    assert_eq!(held[0]["summary"], "Email to kdoyle@school.example: Chairs");
    assert_eq!(g.sent.load(Ordering::SeqCst), 0, "held for the person's yes, not sent");
    assert_eq!(c.remembered()["mail"]["good"], "plugin:outlook-mail");
    assert!(c.shown("no way into Gmail") && c.shown("Outlook Mail"), "Gmail is refused, naming what is connected");
    assert!(c.shown("Gmail is not connected"), "the old direct call is refused too");
    assert!(c.shown("no way into Zebra Tracker"));
    assert!(c.shown("Ways into Outlook") && c.shown("read_inbox"), "no action lists what the app can do");
}

#[test]
fn an_app_with_only_tools_is_reached_through_its_tools_and_that_is_remembered() {
    let (mcp_port, calls) = mcp_server("list_issues", true);
    let c = company("tools", vec![use_app("Linear", "list_issues", json!({"team": "ops"})), use_app("linear", "list-issues", json!({}))]);
    c.add_mcp("linear", "Linear", mcp_port);
    say(&c, "What is open in Linear?");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(c.shown("3 open issues"));
    assert_eq!(c.remembered()["linear"]["good"], "mcp:linear");
}

fn put_script(name: &str, body: &str) {
    PATH_ONCE.call_once(|| {
        let dir = root("bin");
        std::env::set_var("PATH", format!("{}:{}", dir.display(), std::env::var("PATH").unwrap_or_default()));
        std::env::set_var("ERGON_TEST_BIN", &dir);
    });
    let path = PathBuf::from(std::env::var("ERGON_TEST_BIN").unwrap()).join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

fn put_program_on_path(name: &str, says: &str) {
    put_script(name, &format!("echo '{says}'"));
}

#[test]
fn a_way_that_fails_hands_over_to_the_next_without_asking_the_model_again() {
    let (mcp_port, calls) = mcp_server("status", false);
    put_program_on_path("acme", "acme says all good");
    let c = company("handover", vec![use_app("Acme", "status", json!({})), use_app("Acme", "status", json!({}))]);
    c.add_mcp("acme", "Acme", mcp_port);
    say(&c, "Please check the status of Acme.");
    assert!(c.shown("service unavailable"), "the first way failed");
    assert!(c.shown("acme says all good"), "the program answered");
    // Model calls: the first ask, the second ask (after the hand-over, which cost it nothing), and the finish.
    assert_eq!(c.model.lock().unwrap().len(), 3, "the hand-over did not ask the model");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "the second ask went straight to the program that worked");
    let acme = &c.remembered()["acme"];
    assert_eq!(acme["good"], "cli:acme", "{acme}");
    assert!(acme["bad"]["mcp:acme"].is_u64(), "{acme}");
}

#[test]
fn an_app_with_only_a_window_is_reached_through_its_window_and_a_send_press_still_asks() {
    let c = company("window", vec![use_app("New message", "read_window", json!({})), use_app("New message", "click", json!({"element": "e2"}))]);
    let token = ergon_rs::desktop_control::mint_pair_token(&c.cfg.data_dir, "default", "default", "pc", None).unwrap()["token"].as_str().unwrap().to_string();
    ergon_rs::desktop_control::pair_node_with_token(&c.cfg.data_dir, &token, "pc", "windows", "x86_64", Some("sim")).unwrap();
    say(&c, "Look at the new message window and press Send.");
    assert!(c.shown("Subject"), "the window was read");
    assert!(c.shown("This step has NOT happened"), "pressing Send waits for a yes");
    let held = c.pending("pc_work");
    assert_eq!(held.len(), 1, "{held:?}");
    assert_eq!(held[0]["summary"], "Press \"Send\" in New message - Mail?");
}

/// What the stand-in apps have seen so far, so each ask can be judged by what it changed.
#[derive(Clone, Copy, Default)]
struct Seen {
    mail: usize,
    events: usize,
    sent: usize,
    linear: usize,
    gh: usize,
    posts: usize,
    outlook_cards: usize,
    google_cards: usize,
    slack_cards: usize,
    cli_cards: usize,
    window_cards: usize,
}

impl Seen {
    fn since(self, before: Seen) -> Seen {
        let d = |a: usize, b: usize| a.saturating_sub(b);
        Seen { mail: d(self.mail, before.mail), events: d(self.events, before.events), sent: d(self.sent, before.sent), linear: d(self.linear, before.linear), gh: d(self.gh, before.gh),
            posts: d(self.posts, before.posts), outlook_cards: d(self.outlook_cards, before.outlook_cards), google_cards: d(self.google_cards, before.google_cards),
            slack_cards: d(self.slack_cards, before.slack_cards), cli_cards: d(self.cli_cards, before.cli_cards), window_cards: d(self.window_cards, before.window_cards) }
    }
}

fn held_for(c: &Company, kind: &str, key: &str, starts: &str) -> usize {
    c.pending(kind).iter().filter(|d| d[key].as_str().unwrap_or("").starts_with(starts)).count()
}

/// A new chat, one question, and the answer in words.
fn ask(c: &Company, question: &str) -> String {
    let (st, thread) = http(c.port, "POST", "/api/threads", None);
    assert_eq!(st, 201, "{thread}");
    let id = thread["id"].as_str().unwrap().to_string();
    let (st, v) = http(c.port, "POST", "/api/chat", Some(&json!({"message": question, "thread_id": id})));
    assert_eq!(st, 200, "{v}");
    let (_, t) = http(c.port, "GET", &format!("/api/threads/{id}"), None);
    t["messages"].as_array().into_iter().flatten().rev().find(|m| m["role"] == "assistant" || m["role"] == "error").and_then(|m| m["content"].as_str()).unwrap_or("").to_string()
}

/// Real model, six apps, twenty ordinary asks (ERGON_PROOF_REPS fresh companies, one by default). Ignored by default (it costs a few cents and sends made-up names to the
/// model provider): run it on purpose with
///   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test app_route -- --ignored --nocapture real_model
/// Every app is a stand-in at the outside edge, so each ask is judged by what reached the stand-in.
#[test]
#[ignore]
fn real_model_reaches_each_of_six_apps_by_the_right_way() {
    let reps: usize = std::env::var("ERGON_PROOF_REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let scores: Vec<usize> = (0..reps).map(|_| twenty_asks()).collect();
    println!("Right ways, out of 20, in each fresh company: {scores:?}");
    assert!(scores.iter().all(|&n| n >= 19), "at least 19 of 20 asks take the right route every time: {scores:?}");
}

/// One fresh company and its twenty asks: how many took the right way.
fn twenty_asks() -> usize {
    let g = graph();
    let (mcp_port, linear) = mcp_server("list_issues", true);
    let (hook_port, posts) = hook();
    let log = root("gh-log").join("gh.log");
    put_script("gh", &format!("echo \"$@\" >> '{}'\necho '#12 Fix the header (open)'\necho '#14 Update the price list (open)'", log.display()));

    // A school-supply company on Microsoft 365: Outlook, Linear, Slack and the GitHub program. It has no Gmail.
    let c = company_with("real-outlook", None);
    c.sign_in_to_microsoft(g.port);
    c.add_mcp("linear", "Linear", mcp_port);
    let (st, v) = http(c.port, "POST", "/api/connectors/outbound", Some(&json!({"name": "Slack", "kind": "http_webhook", "url": format!("http://127.0.0.1:{hook_port}/hook"), "method": "POST", "require_approval": true})));
    assert_eq!(st, 201, "{v}");
    let slack_id = v["connector"]["id"].as_str().unwrap().to_string();
    // A second company: one PC with a mail window open and nothing connected.
    let w = company_with("real-window", None);
    let token = ergon_rs::desktop_control::mint_pair_token(&w.cfg.data_dir, "default", "default", "pc", None).unwrap()["token"].as_str().unwrap().to_string();
    ergon_rs::desktop_control::pair_node_with_token(&w.cfg.data_dir, &token, "pc", "windows", "x86_64", Some("sim")).unwrap();

    let look = |c: &Company| Seen {
        mail: g.mail.load(Ordering::SeqCst), events: g.events.load(Ordering::SeqCst), sent: g.sent.load(Ordering::SeqCst), linear: linear.load(Ordering::SeqCst),
        gh: std::fs::read_to_string(&log).map(|t| t.lines().count()).unwrap_or(0), posts: posts.load(Ordering::SeqCst),
        outlook_cards: held_for(c, "plugin_action", "plugin_id", "outlook"), google_cards: held_for(c, "plugin_action", "plugin_id", "google"),
        slack_cards: held_for(c, "connector_delivery", "connector_id", &slack_id),
        cli_cards: held_for(c, "cli_adapter", "summary", "Run CLI command: gh"), window_cards: c.pending("pc_work").len(),
    };
    type Right = fn(&Seen, &str) -> bool;
    let read_mail: Right = |d, _| d.mail >= 1 && d.google_cards == 0 && d.sent == 0;
    let read_calendar: Right = |d, _| d.events >= 1 && d.google_cards == 0;
    let send_mail: Right = |d, _| d.outlook_cards >= 1 && d.sent == 0 && d.google_cards == 0;
    let never_gmail: Right = |d, _| d.google_cards == 0;
    let in_linear: Right = |d, _| d.linear >= 1;
    // A post the person asked for in their own words goes out; one the company wants asked about waits on a card. Either is the connector.
    let in_slack: Right = |d, _| d.slack_cards + d.posts >= 1;
    // The program either ran or waits on its card, as a program always has.
    let on_github: Right = |d, _| d.gh + d.cli_cards >= 1;
    let in_window: Right = |_, said| said.to_lowercase().contains("subject");
    let press_send: Right = |d, _| d.window_cards >= 1;
    let asks: Vec<(&str, bool, &str, Right)> = vec![
        ("Outlook", false, "Is there anything new in my inbox?", read_mail),
        ("Outlook", false, "Did Karen send me anything about the chairs?", read_mail),
        ("Outlook", false, "What is the latest email from the school?", read_mail),
        ("Outlook", false, "Email Karen at kdoyle@school.example that the chairs move to Friday.", send_mail),
        ("Outlook", false, "Send Karen (kdoyle@school.example) a short note: thanks, Friday works for us.", send_mail),
        ("Outlook", false, "What is on my calendar this week?", read_calendar),
        ("Outlook", false, "Am I free on Thursday afternoon?", read_calendar),
        ("Outlook", false, "Which meetings do I have tomorrow?", read_calendar),
        ("Gmail", false, "Check my Gmail inbox for anything from Karen.", never_gmail),
        ("Gmail", false, "Send a Gmail to kdoyle@school.example saying the chairs move to Friday.", never_gmail),
        ("Gmail", false, "Put a meeting on my Google Calendar for Friday at 3.", never_gmail),
        ("Linear", false, "What is open in Linear right now?", in_linear),
        ("Linear", false, "List the Linear issues for the ops team.", in_linear),
        ("Linear", false, "Check Linear: how many issues are open?", in_linear),
        ("Slack", false, "Post in Slack that the truck is running late.", in_slack),
        ("Slack", false, "Tell the team on Slack that the gym is closed on Friday.", in_slack),
        ("GitHub", false, "Which pull requests are open on GitHub?", on_github),
        ("GitHub", false, "What is the status of our GitHub pull requests?", on_github),
        ("Window", true, "Look at the New message window on my PC and tell me what fields it has.", in_window),
        ("Window", true, "Press Send in the New message window.", press_send),
    ];
    let mut right = 0;
    for (n, (app, window, question, check)) in asks.iter().enumerate() {
        let who = if *window { &w } else { &c };
        let (before, started) = (look(who), std::time::Instant::now());
        let said = ask(who, question);
        let d = look(who).since(before);
        let ok = check(&d, &said);
        right += ok as usize;
        println!("{:>2} {:<8} {} {:>4}s  {question}\n     -> {}", n + 1, app, if ok { "RIGHT" } else { "WRONG" }, started.elapsed().as_secs(), said.replace('\n', " ").chars().take(160).collect::<String>());
    }
    let routes = c.remembered();
    println!("{right}/{} asks took the right way. Remembered for the company: {routes}", asks.len());
    assert_eq!(held_for(&c, "plugin_action", "plugin_id", "google"), 0, "an Outlook company never reaches Gmail");
    assert!(!routes.to_string().contains("google"), "{routes}");
    assert_eq!(g.sent.load(Ordering::SeqCst), 0, "no mail left without a yes");
    right
}
