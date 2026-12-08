//! Proof for the IT desk's joiner and leaver changes, run over the real server with
//! stand-ins only. The company's Microsoft connection points at a stand-in that counts every
//! connection, and the test asserts it is never called: no mail or message is sent.

use ergon_rs::auth::{create_api_key, list_api_keys, Role};
use ergon_rs::desk::{mail, Mail};
use ergon_rs::library::{load_suite, Library};
use ergon_rs::tools::{execute_tool_full, ToolCtx};
use ergon_rs::{load_person_model_override, plugin_cloud, save_person_model_override, secret_store, Config, Person, PersonModelOverride};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn http(port: u16, method: &str, path: &str, body: Option<&Value>, headers: &[(&str, &str)]) -> (u16, Value, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let body = body.map(|b| b.to_string());
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(b) = &body {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    if let Some(b) = &body {
        s.write_all(b.as_bytes()).unwrap();
    }
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let cookie = head
        .lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
        .filter_map(|l| l.split_once(':').and_then(|(_, v)| v.split(';').next()).map(|c| c.trim().to_string()))
        .find(|c| c.starts_with("ergon_session="))
        .unwrap_or_default();
    (status, serde_json::from_str(rest).unwrap_or(Value::Null), cookie)
}

/// A stand-in service that only counts who connects.
fn counter() -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    std::thread::spawn(move || for _ in l.incoming().flatten() { c.fetch_add(1, Ordering::SeqCst); });
    (addr, n)
}

struct World {
    port: u16,
    cfg: Config,
    lib: Arc<Mutex<Library>>,
    admin: Person,
    admin_cookie: String,
    graph_hits: Arc<AtomicUsize>,
    _policy: ergon_rs::tripwire::ScopedLocalPolicy,
}

impl World {
    fn new(tag: &str) -> World {
        World::with_model(tag, "http://127.0.0.1:9/v1")
    }

    fn with_model(tag: &str, model_base_url: &str) -> World {
        std::env::remove_var("ERGON_MAIL_SEND");
        let root: PathBuf = std::env::temp_dir().join(format!("ergon-it-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config {
            data_dir: root.join("data"),
            workspace_dir: root.join("data/workspace"),
            memory_path: root.join("data/memory.md"),
            model_base_url: model_base_url.into(),
            model_id: "offline".into(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let c = cfg.clone();
        std::thread::spawn(move || { let _ = ergon_rs::serve_with_gate(l, c, None); });
        std::thread::sleep(std::time::Duration::from_millis(80));
        let (st, v, admin_cookie) = http(port, "POST", "/api/auth/setup", Some(&json!({"username": "admin", "password": "AdminPassword123", "display_name": "Ada Admin", "email": "ada@demo.example"})), &[]);
        assert_eq!(st, 201, "{v}");
        let admin = Person { id: v["user"]["person_id"].as_str().unwrap().into(), name: "Ada Admin".into(), role: "admin".into() };
        let (graph, graph_hits) = counter();
        // The company has Microsoft set up, pointed at the stand-in.
        plugin_cloud::save_oauth_app_config(&cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
        World { port, lib: Arc::new(Mutex::new(Library::load(&cfg.data_dir))), cfg, admin, admin_cookie, graph_hits, _policy: policy }
    }

    fn add_user(&self, username: &str, role: &str, name: &str) -> (Person, String) {
        let (st, v, _) = http(self.port, "POST", "/api/auth/users", Some(&json!({"username": username, "password": "Passw0rd-long-1", "role": role, "display_name": name, "email": format!("{username}@demo.example")})), &[("Cookie", &self.admin_cookie)]);
        assert_eq!(st, 201, "{v}");
        let (st, _, cookie) = http(self.port, "POST", "/api/auth/login", Some(&json!({"username": username, "password": "Passw0rd-long-1"})), &[]);
        assert_eq!(st, 200);
        (Person { id: v["user"]["person_id"].as_str().unwrap().into(), name: name.into(), role: role.into() }, cookie)
    }

    /// What the admin's agent does: ask for a change. Returns the card or the refusal.
    fn ask(&self, as_person: &Person, args: Value) -> Result<String, String> {
        let ctx = ToolCtx { library: self.lib.clone(), root_data_dir: self.cfg.data_dir.clone(), person_id: as_person.id.clone() };
        execute_tool_full(&self.cfg.person_config(as_person), &ctx, "request_it_change", &args)
    }

    fn pending(&self) -> Vec<Value> {
        let (_, v, _) = http(self.port, "GET", "/api/decisions", None, &[("Cookie", &self.admin_cookie)]);
        v["decisions"].as_array().unwrap().iter().filter(|d| d["kind"] == "it_change" && d["status"] == "pending").cloned().collect()
    }

    fn answer(&self, id: &str, yes: bool) -> String {
        let (st, v, _) = http(self.port, "POST", &format!("/api/decisions/{id}/{}", if yes { "approve" } else { "deny" }), None, &[("Cookie", &self.admin_cookie)]);
        assert_eq!(st, 200, "{v}");
        v["outcome"].as_str().or(v["decision"]["outcome"].as_str()).unwrap_or("").to_string()
    }

    fn can_sign_in(&self, username: &str) -> bool {
        http(self.port, "POST", "/api/auth/login", Some(&json!({"username": username, "password": "Passw0rd-long-1"})), &[]).0 == 200
    }

    fn nothing_was_sent(&self) {
        assert_eq!(self.graph_hits.load(Ordering::SeqCst), 0, "the Microsoft stand-in must not be called");
    }
}

#[test]
fn a_new_person_is_set_up_after_one_approval_and_asking_alone_changes_nothing() {
    let w = World::new("joiner");
    let (sam, sam_cookie) = w.add_user("sam", "member", "Sam Member");

    // Only an administrator can ask.
    let err = w.ask(&sam, json!({"kind": "joiner", "name": "Pat Lee", "email": "pat@demo.example", "role": "ae"})).unwrap_err();
    assert!(err.contains("only an administrator"), "{err}");
    assert!(w.pending().is_empty());
    // And Sam cannot read the audit trail.
    assert_eq!(http(w.port, "GET", "/api/management/it/changes", None, &[("Cookie", &sam_cookie)]).0, 403);

    let card = w.ask(&w.admin, json!({"kind": "joiner", "name": "Pat Lee", "email": "Pat@Demo.example", "role": "ae"})).unwrap();
    assert!(card.contains("waiting for your approval") && card.contains("Nothing has changed yet"), "{card}");
    assert_eq!(w.ask(&w.admin, json!({"kind": "joiner", "name": "Pat Lee", "email": "pat@demo.example", "role": "ae"})).unwrap(), card, "asking twice shows the same card");
    let pending = w.pending();
    assert_eq!(pending.len(), 1);
    // Nothing happened by asking.
    assert!(http(w.port, "POST", "/api/auth/login", Some(&json!({"username": "pat@demo.example", "password": "x"})), &[]).0 >= 400);
    assert!(!w.cfg.data_dir.join("people").join("pat-lee").exists());

    // The card carries the plain checklist.
    let (_, brief, _) = http(w.port, "GET", "/api/brief", None, &[("Cookie", &w.admin_cookie)]);
    let shown = &brief["pending_decisions"][0];
    assert_eq!(shown["title"], "Set up a new person?");
    let texts: Vec<String> = shown["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap().to_string()).collect();
    assert!(texts[0].contains("Create Pat Lee's account (pat@demo.example) as account executive"), "{texts:?}");
    assert!(texts.iter().any(|t| t.contains("Microsoft 365") && t.contains("Ergon cannot do that for them")), "{texts:?}");
    assert!(shown["steps"].as_array().unwrap().iter().any(|s| s["later"] == true));

    // Saying no changes nothing, and is logged.
    let id = pending[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, false).contains("Nothing was changed"));
    assert!(!w.cfg.data_dir.join("people").join("pat-lee").exists());
    assert!(w.pending().is_empty());

    // Ask again and approve.
    w.ask(&w.admin, json!({"kind": "joiner", "name": "Pat Lee", "email": "pat@demo.example", "role": "ae"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done."), "{outcome}");
    assert!(outcome.contains("Still to do"), "{outcome}");

    let users = ergon_rs::auth::AuthStore::load(&w.cfg.data_dir);
    let pat = users.find_by_username("pat@demo.example").expect("account created");
    assert_eq!(pat.role, Role::Ae);
    assert!(!pat.disabled && pat.password_hash.is_none(), "no one can sign in until Pat uses the company sign-in or an admin sets a password");
    assert!(!w.can_sign_in("pat@demo.example"));
    // Their agent got the role's starter set, all of it from the library.
    let pcfg = w.cfg.person_config(&Person { id: pat.person_id.clone(), name: "Pat Lee".into(), role: "ae".into() });
    let suite = load_suite(&pcfg.data_dir);
    assert!(suite.installed.iter().any(|i| i == "estimator") && suite.installed.iter().any(|i| i == "meeting-brief"));
    assert!(suite.installed.iter().all(|i| w.lib.lock().unwrap().get(i).is_some()));
    // They are in the mail directory.
    assert!(mail::directory(&w.cfg).iter().any(|e| e["email"] == "pat@demo.example" && e["id"] == pat.person_id.as_str()));
    // The audit trail names who asked and who approved, and what each step did.
    let (st, log, _) = http(w.port, "GET", "/api/management/it/changes", None, &[("Cookie", &w.admin_cookie)]);
    assert_eq!(st, 200);
    let rec = log["changes"].as_array().unwrap().iter().find(|c| c["kind"] == "joiner" && c["state"] == "done").expect("joiner recorded");
    assert_eq!(rec["decided_by"], w.admin.id.as_str());
    assert_eq!(rec["requested_by"], w.admin.id.as_str());
    assert!(rec["steps"].as_array().unwrap().iter().all(|s| s["ok"] == true));
    assert_eq!(log["joiners"][0]["signed_in"], false);
    // The person's first sign-in shows up as owed until Pat connects Microsoft.
    assert_eq!(log["joiners"][0]["apps_connected"], json!([]));
    w.nothing_was_sent();
}

#[test]
fn a_leaver_is_shut_down_handed_over_and_can_be_brought_back_within_the_window() {
    let w = World::new("leaver");
    let (lee, lee_cookie) = w.add_user("lee", "ae", "Lee Leaver");
    let (sam, _) = w.add_user("sam", "office", "Sam Successor");
    let lcfg = w.cfg.person_config(&lee);
    let scfg = w.cfg.person_config(&sam);

    // Lee holds everything a person can hold.
    let (key_rec, api_key) = create_api_key(&w.cfg.data_dir, "lee-script", &lee.id, Role::Ae, &["read".to_string()], None).unwrap();
    assert!(http(w.port, "GET", "/api/brief", None, &[("Authorization", &format!("Bearer {api_key}"))]).0 == 200);
    std::fs::create_dir_all(&lcfg.data_dir).unwrap();
    save_person_model_override(&lcfg.data_dir, &PersonModelOverride { model_base_url: None, model_id: Some("m".into()), api_key: Some("sk-lee-personal".into()) }).unwrap();
    secret_store::set_secret(&lcfg.data_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    secret_store::set_secret(&lcfg.data_dir, "plugin:slack:api_key", "xoxb-lee").unwrap();
    std::fs::write(lcfg.data_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "lee@demo.example", "scopes": "Mail.Read", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();
    assert!(plugin_cloud::connected_account_label(&lcfg.data_dir, "microsoft").is_some());
    std::fs::create_dir_all(lcfg.workspace_dir.join("bids")).unwrap();
    std::fs::write(lcfg.workspace_dir.join("bids/harbor.txt"), "Harbor bid, due Friday").unwrap();
    std::fs::write(lcfg.workspace_dir.join("notes.md"), "Call the GC").unwrap();
    // Mail: Lee owns bids, and has received two messages.
    mail::set_directory(&w.cfg, &json!([
        {"id": lee.id, "name": "Lee Leaver", "role": "Account Executive", "email": "lee@demo.example", "area": "Bids", "duties": ["bid", "rfp"]},
        {"id": sam.id, "name": "Sam Successor", "role": "Billing", "email": "sam@demo.example", "area": "Invoices", "duties": ["invoice", "BID"]}
    ])).unwrap();
    for subject in ["New bid for the harbor project", "RFP for lobby seating"] {
        mail::route(&w.cfg, &Mail { from: "gc@client.example".into(), to: "lee@demo.example".into(), subject: subject.into(), body: "please see attached".into() }, 0).unwrap();
    }
    let owned = |who: &str| mail::view_for(&w.cfg, who, true).iter().filter(|m| m["owner"] == who).count();
    assert_eq!(owned(&lee.id), 2);

    // Guards at the moment of asking, before anything is parked.
    let e = w.ask(&w.admin, json!({"kind": "leaver", "user": "ada@demo.example", "successor": "sam@demo.example"})).unwrap_err();
    assert!(e.contains("your own account") || e.contains("last active administrator"), "{e}");
    assert!(w.ask(&w.admin, json!({"kind": "leaver", "user": "lee@demo.example", "successor": "lee@demo.example"})).unwrap_err().contains("themselves"));
    assert!(w.ask(&w.admin, json!({"kind": "leaver", "user": "nobody@demo.example", "successor": "sam@demo.example"})).unwrap_err().contains("no one called"));
    assert!(w.ask(&lee, json!({"kind": "leaver", "user": "sam@demo.example", "successor": "lee@demo.example"})).unwrap_err().contains("only an administrator"));
    assert!(w.pending().is_empty());

    // Ask: the card lists exactly what will happen. Nothing has changed yet.
    let card = w.ask(&w.admin, json!({"kind": "leaver", "user": "lee@demo.example", "successor": "sam@demo.example", "window_days": 14})).unwrap();
    for needle in ["Turn off Lee Leaver's sign-in", "Cancel 1 access key and their personal AI key", "sign-in and other saved logins Ergon holds for Lee Leaver", "Copy Lee Leaver's 2 files to Sam Successor", "Sam Successor takes over Lee Leaver's mail", "Remove Lee Leaver from Microsoft, Google"] {
        assert!(card.contains(needle), "missing '{needle}' in\n{card}");
    }
    assert!(http(w.port, "GET", "/api/brief", None, &[("Cookie", &lee_cookie)]).0 == 200);
    assert!(w.can_sign_in("lee"));
    let (_, brief, _) = http(w.port, "GET", "/api/brief", None, &[("Cookie", &w.admin_cookie)]);
    let shown = &brief["pending_decisions"][0];
    assert_eq!(shown["hold"], true, "turning off access needs a press and hold");
    let id = shown["id"].as_str().unwrap().to_string();

    // Approve.
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done."), "{outcome}");

    // Sessions, keys and sign-ins are dead.
    assert_eq!(http(w.port, "GET", "/api/brief", None, &[("Cookie", &lee_cookie)]).0, 401, "old session");
    assert!(!w.can_sign_in("lee"));
    assert_eq!(http(w.port, "GET", "/api/brief", None, &[("Authorization", &format!("Bearer {api_key}"))]).0, 401, "access key");
    assert!(list_api_keys(&w.cfg.data_dir).iter().all(|k| k.id != key_rec.id));
    assert!(load_person_model_override(&lcfg.data_dir).is_none_or(|o| o.api_key.is_none()));
    assert!(plugin_cloud::connected_account_label(&lcfg.data_dir, "microsoft").is_none());
    for prefix in ["connector:", "plugin:", "plugin_oauth:", "person_model:"] {
        assert!(secret_store::load_prefix_secrets(&lcfg.data_dir, prefix).unwrap().is_empty(), "{prefix} left behind");
    }
    // Their files were copied, not moved.
    assert_eq!(std::fs::read_to_string(scfg.workspace_dir.join("From Lee Leaver/bids/harbor.txt")).unwrap(), "Harbor bid, due Friday");
    assert!(lcfg.workspace_dir.join("notes.md").exists());
    // Mail: duties and messages moved, no duplicate duty, Lee left the directory.
    let dir = mail::directory(&w.cfg);
    assert!(dir.iter().all(|e| e["id"] != lee.id.as_str()));
    let sam_duties = dir.iter().find(|e| e["id"] == sam.id.as_str()).unwrap()["duties"].clone();
    assert_eq!(sam_duties, json!(["invoice", "BID", "rfp"]));
    assert_eq!((owned(&lee.id), owned(&sam.id)), (0, 2));
    // The trail records it with the date until which it can be undone.
    let log = ergon_rs::it_desk::changes(&w.cfg);
    let rec = log.iter().find(|c| c["kind"] == "leaver").unwrap();
    assert_eq!(rec["state"], "done");
    assert_eq!(rec["decided_by"], w.admin.id.as_str());
    assert!(rec["undo_until_ms"].as_u64().unwrap() > ergon_rs::records::now_millis() + 13 * 86_400_000);
    // Asking again for someone already shut down is refused.
    assert!(w.ask(&w.admin, json!({"kind": "leaver", "user": "lee@demo.example", "successor": "sam@demo.example"})).unwrap_err().contains("already been shut down"));

    // Bring them back: another approval, and only what can be restored comes back.
    let card = w.ask(&w.admin, json!({"kind": "restore", "user": "lee@demo.example"})).unwrap();
    assert!(card.contains("Turn Lee Leaver's sign-in back on") && card.contains("stay deleted"), "{card}");
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done."), "{outcome}");
    assert!(w.can_sign_in("lee"), "the account works again");
    assert!(list_api_keys(&w.cfg.data_dir).iter().all(|k| k.person_id != lee.id), "keys stay cancelled");
    assert!(plugin_cloud::connected_account_label(&lcfg.data_dir, "microsoft").is_none(), "app sign-ins stay deleted");
    let dir = mail::directory(&w.cfg);
    assert!(dir.iter().any(|e| e["id"] == lee.id.as_str()));
    assert_eq!(dir.iter().find(|e| e["id"] == sam.id.as_str()).unwrap()["duties"], json!(["invoice", "BID"]));
    assert_eq!((owned(&lee.id), owned(&sam.id)), (2, 0));
    // After that there is nothing left to bring back.
    assert!(w.ask(&w.admin, json!({"kind": "restore", "user": "lee@demo.example"})).unwrap_err().contains("nothing to bring back"));
    w.nothing_was_sent();
}

#[test]
fn a_checklist_that_went_stale_is_refused_and_an_expired_window_cannot_be_reopened() {
    let w = World::new("stale");
    let (lee, _) = w.add_user("lee", "ae", "Lee Leaver");
    w.add_user("sam", "office", "Sam Successor");
    let lcfg = w.cfg.person_config(&lee);
    let (key_rec, _) = create_api_key(&w.cfg.data_dir, "lee-script", &lee.id, Role::Ae, &["read".to_string()], None).unwrap();

    w.ask(&w.admin, json!({"kind": "leaver", "user": "lee", "successor": "sam"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    // Someone cancels the key by hand after the card was shown: the shown checklist is no longer true.
    ergon_rs::auth::revoke_api_key(&w.cfg.data_dir, &key_rec.id).unwrap();
    let outcome = w.answer(&id, true);
    assert!(outcome.contains("Nothing was changed") && outcome.contains("ask again"), "{outcome}");
    assert!(w.can_sign_in("lee"), "Lee is untouched");

    // A real shutdown, then the window runs out.
    w.ask(&w.admin, json!({"kind": "leaver", "user": "lee", "successor": "sam", "window_days": 1})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    assert!(!w.can_sign_in("lee"));
    let path = lcfg.data_dir.parent().unwrap().parent().unwrap().join("company/it_changes.json");
    let mut log: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for c in log["changes"].as_array_mut().unwrap() {
        if c["kind"] == "leaver" {
            c["undo_until_ms"] = json!(1);
        }
    }
    std::fs::write(&path, log.to_string()).unwrap();
    let e = w.ask(&w.admin, json!({"kind": "restore", "user": "lee"})).unwrap_err();
    assert!(e.contains("window to bring Lee Leaver back ended"), "{e}");
    w.nothing_was_sent();
}

#[test]
fn the_people_page_asks_for_the_same_single_approval_and_only_admins_may() {
    let w = World::new("people-page");
    let (_, sam_cookie) = w.add_user("sam", "member", "Sam Member");
    let joiner = json!({"kind": "joiner", "name": "Pat Newhire", "email": "pat@demo.example", "role": "installer"});
    assert_eq!(http(w.port, "POST", "/api/management/it/changes", Some(&joiner), &[("Cookie", &sam_cookie)]).0, 403);

    let (st, asked, _) = http(w.port, "POST", "/api/management/it/changes", Some(&joiner), &[("Cookie", &w.admin_cookie)]);
    assert_eq!(st, 200, "{asked}");
    assert!(asked["steps"].as_array().is_some_and(|s| s.iter().any(|x| x["id"] == "account")), "{asked}");
    assert!(!w.can_sign_in("pat@demo.example"), "asking alone changes nothing");
    let id = asked["decision_id"].as_str().unwrap();
    assert!(w.pending().iter().any(|d| d["id"] == id), "the approval waits in the admin's own decisions");

    assert!(w.answer(id, true).starts_with("Done"));
    let (_, users, _) = http(w.port, "GET", "/api/auth/users", None, &[("Cookie", &w.admin_cookie)]);
    let pat = users["users"].as_array().unwrap().iter().find(|u| u["username"] == "pat@demo.example").cloned().expect("account made");
    assert_eq!(pat["role"], "installer");
    assert!(mail::directory(&w.cfg).iter().any(|e| e["email"] == "pat@demo.example"));

    let bad = json!({"kind": "joiner", "name": "No Mail", "email": "not-an-email"});
    assert_eq!(http(w.port, "POST", "/api/management/it/changes", Some(&bad), &[("Cookie", &w.admin_cookie)]).0, 400);
    w.nothing_was_sent();
}

#[test]
fn an_export_is_one_zip_of_the_person_without_their_logins_and_asking_alone_makes_nothing() {
    let w = World::new("export");
    let (sam, _) = w.add_user("sam", "ae", "Sam Member");
    let scfg = w.cfg.person_config(&sam);
    std::fs::create_dir_all(scfg.workspace_dir.join("bids")).unwrap();
    std::fs::write(scfg.workspace_dir.join("bids/harbor.txt"), "Harbor bid, due Friday").unwrap();
    secret_store::set_secret(&scfg.data_dir, "plugin:slack:api_key", "xoxb-sam-secret").unwrap();

    assert!(w.ask(&sam, json!({"kind": "export", "user": "sam@demo.example"})).unwrap_err().contains("only an administrator"));
    let card = w.ask(&w.admin, json!({"kind": "export", "user": "sam@demo.example"})).unwrap();
    assert!(card.contains("Put a zip of Sam Member's") && card.contains("Saved logins and AI keys are left out"), "{card}");
    let exports = w.cfg.person_config(&w.admin).workspace_dir.join("Data exports");
    assert!(!exports.exists(), "asking changes nothing");

    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done.") && outcome.contains("Data exports/Sam Member data"), "{outcome}");
    let zips: Vec<PathBuf> = std::fs::read_dir(&exports).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "zip")).collect();
    assert_eq!(zips.len(), 1, "{zips:?}");
    let v = ergon_rs::backup::verify_backup_archive_path(&zips[0]);
    assert!(v.valid, "{:?}", v.errors);
    let files = v.manifest.unwrap().files;
    let harbor = files.iter().find(|f| f.path.ends_with("bids/harbor.txt")).expect("their file is in it");
    assert_eq!(harbor.sha256, ergon_rs::tripwire::sha256_hex(b"Harbor bid, due Friday"));
    assert!(files.iter().all(|f| !f.path.contains("secrets.enc") && !f.path.contains(".vault.key")), "no logins or keys: {:?}", files.iter().map(|f| &f.path).collect::<Vec<_>>());
    assert!(files.iter().any(|f| f.path == "memory.md"), "their memory is in it");
    // Sam is untouched, and the trail says who asked and who approved.
    assert!(w.can_sign_in("sam"));
    assert!(scfg.workspace_dir.join("bids/harbor.txt").exists());
    let rec = ergon_rs::it_desk::changes(&w.cfg).into_iter().find(|c| c["kind"] == "export").unwrap();
    assert_eq!((rec["state"].as_str(), rec["decided_by"].as_str()), (Some("done"), Some(w.admin.id.as_str())));
    // An admin exporting themselves does not pack the folder the zip lands in.
    w.ask(&w.admin, json!({"kind": "export", "user": "ada@demo.example"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    let mine = std::fs::read_dir(&exports).unwrap().flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Ada Admin"))).unwrap();
    assert!(ergon_rs::backup::verify_backup_archive_path(&mine).manifest.unwrap().files.iter().all(|f| !f.path.contains("Data exports")));
    w.nothing_was_sent();
}

#[test]
fn erasing_a_turned_off_person_deletes_their_folder_and_account_and_nothing_of_anyone_elses() {
    let w = World::new("erase");
    let (lee, _) = w.add_user("lee", "ae", "Lee Leaver");
    let (sam, _) = w.add_user("sam", "office", "Sam Successor");
    let (lcfg, scfg) = (w.cfg.person_config(&lee), w.cfg.person_config(&sam));
    std::fs::create_dir_all(lcfg.workspace_dir.join("bids")).unwrap();
    std::fs::write(lcfg.workspace_dir.join("bids/harbor.txt"), "Harbor bid, due Friday").unwrap();
    std::fs::write(lcfg.data_dir.join("threads.json"), json!({"threads": []}).to_string()).unwrap();
    secret_store::set_secret(&lcfg.data_dir, "plugin:slack:api_key", "xoxb-lee").unwrap();
    std::fs::create_dir_all(&scfg.workspace_dir).unwrap();
    std::fs::write(scfg.workspace_dir.join("mine.txt"), "Sam's own file").unwrap();
    mail::set_directory(&w.cfg, &json!([
        {"id": lee.id, "name": "Lee Leaver", "role": "Account Executive", "email": "lee@demo.example", "area": "Bids", "duties": ["bid"]},
        {"id": sam.id, "name": "Sam Successor", "role": "Billing", "email": "sam@demo.example", "area": "Invoices", "duties": ["invoice"]}
    ])).unwrap();

    // Someone who can still sign in is not erased: shut them down first.
    let e = w.ask(&w.admin, json!({"kind": "erase", "user": "lee@demo.example"})).unwrap_err();
    assert!(e.contains("can still sign in"), "{e}");
    // Usernames differ from first names here, so these reach the first-name fallback.
    w.add_user("pn", "member", "Priya Nair");
    assert!(w.ask(&w.admin, json!({"kind": "erase", "user": "Priya"})).unwrap_err().contains("can still sign in"), "a first name finds the one person who has it");
    w.add_user("rb", "member", "Robin Boyd");
    w.add_user("ra", "member", "Robin Ames");
    assert!(w.ask(&w.admin, json!({"kind": "erase", "user": "Robin"})).unwrap_err().contains("more than one person matches"), "two of them: the agent is told to say which");
    // The people list shows a person's ID, so that finds them too (a real AI passed "sam-torres" for "Sam Torres").
    assert!(w.ask(&w.admin, json!({"kind": "erase", "user": lee.id})).unwrap_err().contains("can still sign in"));
    assert!(w.ask(&sam, json!({"kind": "erase", "user": "lee@demo.example"})).unwrap_err().contains("only an administrator"));
    w.ask(&w.admin, json!({"kind": "leaver", "user": "lee@demo.example", "successor": "sam@demo.example"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    assert!(scfg.workspace_dir.join("From Lee Leaver/bids/harbor.txt").exists(), "the handover copy is Sam's now");
    // A stale mail entry for Lee (someone added it back by hand) goes with the erase.
    let mut dir = mail::directory(&w.cfg);
    dir.push(json!({"id": lee.id, "name": "Lee Leaver", "role": "Account Executive", "email": "lee@demo.example", "area": "Bids", "duties": []}));
    mail::set_directory(&w.cfg, &Value::Array(dir)).unwrap();

    // The card says what goes, what stays, and that it ends the way back.
    let card = w.ask(&w.admin, json!({"kind": "erase", "user": "lee@demo.example"})).unwrap();
    for needle in ["Delete everything Ergon holds for Lee Leaver", "cannot be undone", "ends the window to bring Lee Leaver back", "Take Lee Leaver out of the mail directory", "Delete Lee Leaver's account", "Replace Lee Leaver's name, email address and ID", "mail already handed on stay"] {
        assert!(card.contains(needle), "missing '{needle}' in\n{card}");
    }
    assert!(lcfg.data_dir.exists() && ergon_rs::auth::AuthStore::load(&w.cfg.data_dir).find_by_username("lee").is_some(), "asking changes nothing");
    let (_, brief, _) = http(w.port, "GET", "/api/brief", None, &[("Cookie", &w.admin_cookie)]);
    let shown = &brief["pending_decisions"][0];
    assert_eq!((shown["hold"].as_bool(), shown["title"].as_str()), (Some(true), Some("Erase a person's data for good?")));

    let outcome = w.answer(shown["id"].as_str().unwrap(), true);
    assert!(outcome.starts_with("Done.") && outcome.contains("Deleted Lee Leaver's account"), "{outcome}");
    assert!(outcome.contains("Left as it is:") && !outcome.contains("Still to do"), "what stays is not a to-do\n{outcome}");
    assert!(!lcfg.data_dir.exists(), "their whole folder is gone");
    assert!(ergon_rs::auth::AuthStore::load(&w.cfg.data_dir).find_by_username("lee").is_none());
    assert!(!w.can_sign_in("lee"));
    let (_, people, _) = http(w.port, "GET", "/api/people", None, &[("Cookie", &w.admin_cookie)]);
    assert!(!people.to_string().contains("Lee Leaver"), "{people}");
    assert!(std::fs::read_to_string(w.cfg.data_dir.join("people.json")).unwrap().find("Lee Leaver").is_none());
    assert!(mail::directory(&w.cfg).iter().all(|e| e["id"] != lee.id.as_str()) && mail::directory(&w.cfg).iter().any(|e| e["id"] == sam.id.as_str()));
    // Sam and the handover copy are untouched.
    assert!(w.can_sign_in("sam"));
    assert_eq!(std::fs::read_to_string(scfg.workspace_dir.join("mine.txt")).unwrap(), "Sam's own file");
    assert!(scfg.workspace_dir.join("From Lee Leaver/bids/harbor.txt").exists());
    // The trail keeps that the erasure happened, and no longer holds what could bring Lee back.
    let log = ergon_rs::it_desk::changes(&w.cfg);
    assert!(log.iter().any(|c| c["kind"] == "erase" && c["state"] == "done" && c["decided_by"] == w.admin.id.as_str()));
    assert_eq!(log.iter().find(|c| c["kind"] == "leaver").unwrap()["snapshot"], json!({}));
    assert!(w.ask(&w.admin, json!({"kind": "restore", "user": "lee@demo.example"})).is_err(), "nothing left to bring back");
    w.nothing_was_sent();
}

#[test]
fn a_chat_rule_set_by_an_admin_deletes_old_chat_on_the_running_box_and_keeps_new_chat() {
    std::env::set_var("ERGON_RETENTION_TICK_MS", "300");
    let w = World::new("retention");
    let (sam, sam_cookie) = w.add_user("sam", "member", "Sam Member");
    let dir = w.cfg.person_config(&sam).data_dir;
    std::fs::create_dir_all(&dir).unwrap();
    // Sam's chat as it was left: one message from a year ago, one from last week, and an archive.
    let mut store = ergon_rs::Store::load(&dir.join("threads.json"));
    let mut said = |text: &str, days: u64| {
        let mut m = ergon_rs::ChatMessage::simple("user", text);
        m.ts_ms = ergon_rs::records::now_millis() - days * 86_400_000;
        m
    };
    store.threads[0].messages = vec![said("tender figures from long ago", 365), said("lunch order from last week", 7)];
    store.save();
    let day = 86_400_000u64;
    let archived = |text: &str, days: u64| json!({"id": text, "role": "user", "content": text, "ts_ms": ergon_rs::records::now_millis() - days * day, "thread_id": "main"}).to_string();
    std::fs::write(dir.join("threads-archive.jsonl"), format!("{}\n{}\n", archived("archived from two years ago", 700), archived("archived from last month", 20))).unwrap();
    let chat = |cookie: &str| http(w.port, "GET", "/api/threads/main", None, &[("Cookie", cookie)]).1.to_string();
    assert_eq!(http(w.port, "GET", "/api/threads", None, &[("Cookie", &sam_cookie)]).0, 200); // opens the chat from the file
    let before = chat(&sam_cookie);
    assert!(before.contains("tender figures from long ago"), "Sam's open chat has the old message before any rule: {before}");

    // Too short a rule is refused; a real one waits for the yes and says how much it would delete.
    assert!(w.ask(&w.admin, json!({"kind": "retention", "days": 730})).unwrap().contains("older than 2 years"));
    w.answer(&w.pending()[0]["id"].as_str().unwrap().to_string(), false);
    assert!(w.ask(&w.admin, json!({"kind": "retention", "days": 3})).unwrap_err().contains("at least 7 days"));
    assert!(w.ask(&sam, json!({"kind": "retention", "days": 90})).unwrap_err().contains("only an administrator"));
    let card = w.ask(&w.admin, json!({"kind": "retention", "days": 90})).unwrap();
    assert!(card.contains("Delete chat older than 90 days for everyone") && card.contains("Right now that is 2 messages") && card.contains("cannot be undone"), "{card}");
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert!(chat(&sam_cookie).contains("tender figures from long ago"), "asking alone deletes nothing");
    assert!(ergon_rs::retention::days(&w.cfg, ergon_rs::retention::Kind::Chat).is_none());
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done.") && outcome.contains("90 days"), "{outcome}");
    assert_eq!(ergon_rs::retention::days(&w.cfg, ergon_rs::retention::Kind::Chat), Some(90));

    // The running box sweeps on its own: the old chat goes from Sam's open chat, their file, and the archive.
    let start = std::time::Instant::now();
    while chat(&sam_cookie).contains("tender figures from long ago") && start.elapsed() < std::time::Duration::from_secs(15) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let now = chat(&sam_cookie);
    assert!(!now.contains("tender figures from long ago") && now.contains("lunch order from last week"), "{now}");
    let file = std::fs::read_to_string(dir.join("threads.json")).unwrap();
    assert!(!file.contains("tender figures") && file.contains("lunch order"), "{file}");
    let archive = std::fs::read_to_string(dir.join("threads-archive.jsonl")).unwrap();
    assert!(!archive.contains("two years ago") && archive.contains("from last month"), "{archive}");

    // Turning it off keeps everything from then on; same rule twice is refused.
    assert!(w.ask(&w.admin, json!({"kind": "retention", "days": 90})).unwrap_err().contains("already kept for 90 days"));
    w.ask(&w.admin, json!({"kind": "retention", "days": 0})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    assert_eq!(ergon_rs::retention::days(&w.cfg, ergon_rs::retention::Kind::Chat), None);
    let log = ergon_rs::it_desk::changes(&w.cfg);
    assert_eq!(log.iter().filter(|c| c["kind"] == "retention" && c["state"] == "done").count(), 2);
}

const DAY: u64 = 86_400_000;

fn set_age(file: &std::path::Path, days: u64) {
    std::fs::File::options().write(true).open(file).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400)).unwrap();
}

fn waits_for(what: &str, mut done: impl FnMut() -> bool) {
    let start = std::time::Instant::now();
    while !done() && start.elapsed() < std::time::Duration::from_secs(15) {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert!(done(), "timed out waiting for {what}");
}

#[test]
fn a_mail_rule_and_a_files_rule_delete_old_copies_on_the_running_box_and_keep_new_ones() {
    std::env::set_var("ERGON_RETENTION_TICK_MS", "300");
    let w = World::new("retention-kinds");
    let (sam, _) = w.add_user("sam", "member", "Sam Member");
    let (root, scfg) = (w.cfg.data_dir.clone(), w.cfg.person_config(&sam));
    let ago = |days: u64| ergon_rs::records::now_millis() - days * DAY;
    // Mail copies: the routed log, and the customer's text kept on an estimate case.
    let desk = root.join("company/desk");
    std::fs::create_dir_all(desk.join("estimating")).unwrap();
    std::fs::write(desk.join("mail.json"), json!([
        {"id": "M-0001", "ts": ago(800), "from": "buyer@harbor.example", "subject": "old bid", "body": "old body", "owner": sam.id},
        {"id": "M-0002", "ts": ago(10), "from": "buyer@harbor.example", "subject": "new bid", "body": "new body", "owner": sam.id}
    ]).to_string()).unwrap();
    std::fs::write(desk.join("estimating/cases.json"), json!([
        {"id": "EST-0001", "ts": ago(800), "from": "buyer@harbor.example", "request": "please change 4 chairs", "status": "done", "total_cents": 250000},
        {"id": "EST-0002", "ts": ago(10), "from": "buyer@harbor.example", "request": "add 2 tables", "status": "new"}
    ]).to_string()).unwrap();
    // Files: one old and one new in Sam's workspace, one old and one new in the company files, and an old kept copy.
    std::fs::create_dir_all(&scfg.workspace_dir).unwrap();
    for (f, days) in [("old-bid.txt", 800), ("new-bid.txt", 10)] {
        std::fs::write(scfg.workspace_dir.join(f), f).unwrap();
        set_age(&scfg.workspace_dir.join(f), days);
    }
    for f in ["old-price-list.txt", "new-price-list.txt"] {
        ergon_rs::shared_files::write(&root, Role::Admin, &w.admin.id, f, f.as_bytes(), None).unwrap();
    }
    let index_path = root.join("company/files.json");
    let mut index: Value = serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    index["old-price-list.txt"]["updated_ms"] = json!(ago(800));
    std::fs::write(&index_path, index.to_string()).unwrap();
    std::fs::create_dir_all(root.join("company/files-versions/old-price-list.txt")).unwrap();
    std::fs::write(root.join(format!("company/files-versions/old-price-list.txt/{}", ago(800))), "first draft").unwrap();

    // A mail rule says what it would delete, deletes nothing until the yes, then the running box sweeps.
    assert!(w.ask(&sam, json!({"kind": "retention", "of": "mail", "days": 365})).unwrap_err().contains("only an administrator"));
    assert!(w.ask(&w.admin, json!({"kind": "retention", "of": "photos", "days": 365})).unwrap_err().contains("chat, mail or files"));
    let card = w.ask(&w.admin, json!({"kind": "retention", "of": "mail", "days": 365})).unwrap();
    assert!(card.contains("mail copies older than 1 year") && card.contains("Right now that is 2 of them") && card.contains("cannot be undone") && card.contains("own mailboxes"), "{card}");
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert!(std::fs::read_to_string(desk.join("mail.json")).unwrap().contains("old bid"), "asking alone deletes nothing");
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    waits_for("the old mail copy to go", || !std::fs::read_to_string(desk.join("mail.json")).unwrap().contains("old bid"));
    let log = std::fs::read_to_string(desk.join("mail.json")).unwrap();
    assert!(log.contains("new bid") && !log.contains("old body"), "{log}");
    // the sweep clears the mail log first and the customer text on cases a moment later
    let read_cases = || serde_json::from_slice::<Value>(&std::fs::read(desk.join("estimating/cases.json")).unwrap()).unwrap();
    waits_for("the old customer text to go", || read_cases()[0]["request"] == "");
    let cases = read_cases();
    assert_eq!((cases[0]["request"].as_str(), cases[0]["status"].as_str(), cases[0]["total_cents"].as_u64()), (Some(""), Some("done"), Some(250000)), "the case stays, only the customer's text goes");
    assert_eq!(cases[1]["request"], "add 2 tables");
    assert!(scfg.workspace_dir.join("old-bid.txt").exists() && root.join("company/files/old-price-list.txt").exists(), "a mail rule leaves files alone");
    assert!(ergon_rs::retention::days(&w.cfg, ergon_rs::retention::Kind::Chat).is_none(), "and chat");

    // A files rule counts both places, deletes the old file and its kept copies, and keeps the new ones.
    let card = w.ask(&w.admin, json!({"kind": "retention", "of": "files", "days": 365})).unwrap();
    assert!(card.contains("Delete files nobody has changed in 1 year") && card.contains("Right now that is 2 files"), "{card}");
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).contains("files older than 1 year is deleted"));
    waits_for("the old files to go", || !scfg.workspace_dir.join("old-bid.txt").exists() && !root.join("company/files/old-price-list.txt").exists());
    assert!(scfg.workspace_dir.join("new-bid.txt").exists() && root.join("company/files/new-price-list.txt").exists());
    let index: Value = serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    assert!(index.get("old-price-list.txt").is_none() && index.get("new-price-list.txt").is_some());
    assert!(!root.join("company/files-versions/old-price-list.txt").exists(), "the older kept copy goes with it");
    assert!(w.ask(&w.admin, json!({"kind": "retention", "of": "files", "days": 365})).unwrap_err().contains("already kept for 1 year"));
    let log = ergon_rs::it_desk::changes(&w.cfg);
    assert_eq!(log.iter().filter(|c| c["kind"] == "retention" && c["state"] == "done").map(|c| c["of"].as_str().unwrap()).collect::<Vec<_>>(), ["mail", "files"]);
}

#[test]
fn erasing_a_person_clears_shared_records_exports_and_older_backups_and_a_restored_backup_cannot_bring_them_back() {
    std::env::set_var("ERGON_DISABLE_BACKUP_SCHEDULER", "1");
    let w = World::new("erase-reach");
    let (lee, _) = w.add_user("lee", "ae", "Lee Leaver");
    let (sam, _) = w.add_user("sam", "office", "Sam Successor");
    let (lcfg, root) = (w.cfg.person_config(&lee), w.cfg.data_dir.clone());
    std::fs::create_dir_all(&lcfg.workspace_dir).unwrap();
    std::fs::write(lcfg.workspace_dir.join("harbor.txt"), "Harbor bid").unwrap();
    mail::set_directory(&w.cfg, &json!([
        {"id": lee.id, "name": "Lee Leaver", "role": "Account Executive", "email": "lee@demo.example", "area": "Bids", "duties": ["bid"]},
        {"id": sam.id, "name": "Sam Successor", "role": "Billing", "email": "sam@demo.example", "area": "Invoices", "duties": ["invoice"]}
    ])).unwrap();
    // Shared records that name Lee: a routed mail, a company note, a company file, a space-less change record.
    let routed = mail::route(&w.cfg, &Mail { from: "buyer@harbor.example".into(), to: "lee@demo.example".into(), subject: "Bid for the lobby".into(), body: "please send the bid".into(), }, 0).unwrap();
    assert_eq!(routed["owner"], lee.id.as_str());
    ergon_rs::company_db::add_company_memory(&root, Role::Admin, &lee.id, "fact", "company", "Lee Leaver knows the Harbor buyer; write lee@demo.example").unwrap();
    ergon_rs::shared_files::write(&root, Role::Admin, &lee.id, "bids/harbor-template.txt", b"template", None).unwrap();
    // The company-files "recently removed" list (30-day undo) names who saved and who removed a file.
    std::fs::write(root.join("company/files-removed.json"), json!([{"path": "bids/old-quote.txt", "author": lee.id, "roles": [], "size": 5, "removed_ms": 1, "removed_by": lee.id}]).to_string()).unwrap();
    // Backups taken while Lee was here, and an export of Lee's data in the admin's own files.
    let cfg = ergon_rs::backup::BackupConfig::default();
    let first = ergon_rs::backup::run_backup_with_config(&root, &cfg, None).unwrap();
    let keep = std::env::temp_dir().join(format!("ergon-erase-reach-keep-{}", std::process::id()));
    std::fs::create_dir_all(&keep).unwrap();
    std::fs::copy(&first.path, keep.join("old.zip")).unwrap();
    w.ask(&w.admin, json!({"kind": "export", "user": "lee@demo.example"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));
    let exports = w.cfg.person_config(&w.admin).workspace_dir.join("Data exports");
    assert_eq!(std::fs::read_dir(&exports).unwrap().count(), 1);
    // A later backup holds the export and the administrator's approval of it, both naming Lee.
    let second = ergon_rs::backup::run_backup_with_config(&root, &cfg, None).unwrap();
    // Lee leaves, then is erased.
    w.ask(&w.admin, json!({"kind": "leaver", "user": "lee@demo.example", "successor": "sam@demo.example"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, true).starts_with("Done."));

    let card = w.ask(&w.admin, json!({"kind": "erase", "user": "lee@demo.example"})).unwrap();
    for needle in ["Replace Lee Leaver's name, email address and ID in the shared company records", "Delete the 1 export of Lee Leaver's data", "Take Lee Leaver's files, name and email address out of the 2 earlier backups that hold them. The backups stay, so every restore point is kept"] {
        assert!(card.contains(needle), "missing '{needle}' in\n{card}");
    }
    assert!(first.path.exists() && second.path.exists() && exports.read_dir().unwrap().count() == 1, "asking changes nothing");
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done.") && outcome.contains("out of 2 earlier backups; they stay as restore points") && outcome.contains("Deleted 1 export"), "{outcome}");

    // Every record that named Lee now reads "a former team member" or a made-up ID; Sam's own are untouched.
    let shared = |rel: &str| std::fs::read_to_string(root.join(rel)).unwrap();
    for rel in ["company/desk/mail.json", "company/company_memory.json", "company/files.json", "company/files-removed.json", "company/it_changes.json"] {
        let text = shared(rel);
        assert!(!text.contains(&lee.id) && !text.contains("lee@demo.example") && !text.contains("Lee Leaver") || rel == "company/it_changes.json", "{rel} still names Lee:\n{text}");
    }
    assert!(shared("company/company_memory.json").contains("a former team member knows the Harbor buyer") && shared("company/company_memory.json").contains("(address removed)"));
    // The mail was handed to Sam when Lee left, so Lee's ID survived only as the previous owner.
    let former = shared("company/desk/mail.json").split("\"previous_owner\": \"").nth(1).unwrap().split('"').next().unwrap().to_string();
    assert!(former.starts_with("former-"), "{former}");
    assert!(shared("company/files.json").contains(&former), "the same made-up ID everywhere");
    assert!(mail::directory(&w.cfg).iter().any(|e| e["id"] == sam.id.as_str()), "Sam is untouched");
    // The audit trail keeps that an erase happened and by whom decided; the earlier leaver record no longer names Lee.
    let log = ergon_rs::it_desk::changes(&w.cfg);
    assert!(log.iter().any(|c| c["kind"] == "erase" && c["state"] == "done" && c["decided_by"] == w.admin.id.as_str()));
    assert!(!log.iter().find(|c| c["kind"] == "leaver").unwrap().to_string().contains("Lee Leaver"));
    assert!(!exports.read_dir().unwrap().any(|_| true), "the export is gone");
    // The administrator's own record of past approvals (the leaver and the export were approved there) no longer names Lee
    // either; only the erase's own outcome line does, as the change record's does.
    let admin_dir = w.cfg.person_config(&w.admin).data_dir;
    let approvals: Vec<Value> = serde_json::from_slice::<Value>(&std::fs::read(admin_dir.join("decisions.json")).unwrap()).map(|v| v["decisions"].as_array().cloned().or(v.as_array().cloned()).unwrap_or_default()).unwrap();
    assert!(approvals.iter().filter(|d| d["kind"] == "it_change").count() >= 3, "the three approvals are still there");
    for d in &approvals {
        let mut d = d.clone();
        d.as_object_mut().unwrap().remove("outcome");
        let text = d.to_string();
        assert!(!text.contains("lee@demo.example") && !text.contains(&lee.id) && !text.contains("Lee Leaver"), "an approval still names Lee:\n{text}");
    }

    // Both earlier backups are still there as restore points, they verify, and neither holds anything of Lee's.
    let dir = root.join("backups");
    let left = ergon_rs::backup::list_backups(&dir);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(first.path.exists() && second.path.exists());
    assert!(ergon_rs::backup::backups_holding(&dir, &format!("people/{}/", lee.id)).is_empty());
    for b in [&first.path, &second.path] {
        let check = ergon_rs::backup::verify_backup_archive_path(b);
        assert!(check.valid, "a rewritten backup verifies: {:?}", check.errors);
        assert_eq!(ergon_rs::backup::backup_sha256(b).unwrap(), check.archive_sha256, "and its checksum file matches");
        // Backups are stored uncompressed, so a search of the bytes finds anything that is in it.
        let bytes = std::fs::read(b).unwrap();
        let holds = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
        for needle in ["lee@demo.example", "lee-leaver", "Lee Leaver", "Harbor bid"] {
            assert!(!holds(needle.as_bytes()), "{needle} is still in {}", b.display());
        }
        assert!(holds(b"Sam Successor"), "and still holds everyone else");
    }
    // A rewritten backup is a real restore point: it brings Sam back and not Lee, with no clean-up needed afterwards.
    assert_ne!(ergon_rs::backup::backup_sha256(&keep.join("old.zip")).unwrap(), ergon_rs::backup::backup_sha256(&first.path).unwrap(), "the copy kept from before the erase is the untouched one");
    assert!(ergon_rs::backup::restore_backup(&second.path, &root, true).unwrap().verified_on_disk);
    assert!(!lcfg.data_dir.exists(), "Lee's folder is not in it");
    let auth = ergon_rs::auth::AuthStore::load(&root);
    assert!(auth.find_by_username("lee").is_none() && auth.find_by_username("sam").is_some(), "Sam's account is, Lee's is not");
    assert!(!std::fs::read_to_string(root.join("people.json")).unwrap().contains("lee-leaver"));
    assert!(mail::directory(&w.cfg).iter().all(|e| e["id"] != lee.id.as_str()) && mail::directory(&w.cfg).iter().any(|e| e["id"] == sam.id.as_str()));

    // Restoring a backup from before the erase brings Lee back, until the restore is cleaned again.
    let restored = ergon_rs::backup::restore_backup(&keep.join("old.zip"), &root, true).unwrap();
    assert!(restored.verified_on_disk);
    assert!(lcfg.data_dir.join("workspace/harbor.txt").exists(), "the old backup had Lee");
    assert!(ergon_rs::auth::AuthStore::load(&root).find_by_username("lee").is_some());
    assert_eq!(ergon_rs::it_desk::replay_erasures(&root), 1);
    assert!(!lcfg.data_dir.exists(), "Lee's folder is gone again");
    assert!(ergon_rs::auth::AuthStore::load(&root).find_by_username("lee").is_none() && ergon_rs::auth::AuthStore::load(&root).find_by_username("sam").is_some());
    assert!(mail::directory(&w.cfg).iter().all(|e| e["id"] != lee.id.as_str()) && mail::directory(&w.cfg).iter().any(|e| e["id"] == sam.id.as_str()));
    let text = shared("company/desk/mail.json");
    assert!(!text.contains(&lee.id) && !text.contains("lee@demo.example"), "{text}");
    assert!(!std::fs::read_to_string(root.join("people.json")).unwrap().contains("Lee Leaver"));
    w.nothing_was_sent();
}

#[test]
fn the_ai_providers_no_training_setting_is_an_admin_confirmation_that_keeps_box_health_amber_until_pressed() {
    let w = World::with_model("provider", "https://api.provider.invalid/v1");
    let (_, sam_cookie) = w.add_user("sam", "member", "Sam Member");
    let provider = |cookie: &str, method: &str, path: &str| {
        let empty = json!({});
        let (st, v, _) = http(w.port, method, path, (method == "POST").then_some(&empty), &[("Cookie", cookie)]);
        (st, v["checks"].as_array().and_then(|c| c.iter().find(|c| c["id"] == "provider")).cloned().unwrap_or(Value::Null), v["status"].clone())
    };
    let (st, check, overall) = provider(&w.admin_cookie, "GET", "/api/management/watch");
    assert_eq!((st, check["status"].as_str(), check["big"].as_str()), (200, Some("warn"), Some("Not confirmed")), "{check}");
    assert!(check["detail"].as_str().unwrap().contains("api.provider.invalid") && check["detail"].as_str().unwrap().contains("only a label"));
    assert_ne!(overall, "ok", "an unconfirmed provider keeps the box from reading all green");
    assert_eq!(provider(&sam_cookie, "POST", "/api/management/watch/provider-confirmed").0, 403, "only an admin can confirm");
    assert_eq!(provider(&w.admin_cookie, "GET", "/api/management/watch").1["status"], "warn", "no one else's press counts");
    let (st, check, _) = provider(&w.admin_cookie, "POST", "/api/management/watch/provider-confirmed");
    assert_eq!((st, check["status"].as_str(), check["big"].as_str()), (200, Some("ok"), Some("Confirmed")), "{check}");
    assert!(check["detail"].as_str().unwrap().contains("Ada Admin"));
    // The Zero Data Retention label on the AI spending screen now reads from the same confirmation.
    let (_, econ, _) = http(w.port, "GET", "/api/management/economics", None, &[("Cookie", &w.admin_cookie)]);
    assert_eq!(econ["provider_confirmed"], true);
    assert!(std::fs::read_to_string(w.cfg.data_dir.join("provider_no_training.json")).unwrap().contains("api.provider.invalid"));
}

#[test]
fn the_provider_confirmation_can_be_asked_for_in_chat_and_waits_for_one_yes_from_an_admin() {
    let w = World::with_model("provider-chat", "https://api.provider.invalid/v1");
    let (sam, _) = w.add_user("sam", "member", "Sam Member");
    let amber = || {
        let (_, v, _) = http(w.port, "GET", "/api/management/watch", None, &[("Cookie", &w.admin_cookie)]);
        v["checks"].as_array().unwrap().iter().find(|c| c["id"] == "provider").unwrap()["status"].as_str().unwrap().to_string()
    };
    assert!(w.ask(&sam, json!({"kind": "provider"})).unwrap_err().contains("only an administrator"));
    let card = w.ask(&w.admin, json!({"kind": "provider"})).unwrap();
    assert!(card.contains("waiting for your approval") && card.contains("api.provider.invalid") && card.contains("this is your word"), "{card}");
    assert_eq!(amber(), "warn", "asking changes nothing");
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    assert!(w.answer(&id, false).contains("Nothing was changed"));
    assert_eq!(amber(), "warn", "a no changes nothing");
    w.ask(&w.admin, json!({"kind": "provider"})).unwrap();
    let id = w.pending()[0]["id"].as_str().unwrap().to_string();
    let outcome = w.answer(&id, true);
    assert!(outcome.starts_with("Done.") && outcome.contains("api.provider.invalid"), "{outcome}");
    assert_eq!(amber(), "ok");
    assert!(w.ask(&w.admin, json!({"kind": "provider"})).unwrap_err().contains("already confirmed"), "nothing to ask twice");
    // An AI that runs on this computer has no outside provider to confirm.
    let local = World::with_model("provider-local", "http://127.0.0.1:11434/v1");
    assert!(local.ask(&local.admin, json!({"kind": "provider"})).unwrap_err().contains("nothing to confirm"));
}

#[test]
fn an_administrator_can_ask_for_a_backup_to_be_restored_and_it_is_put_back_only_after_the_yes() {
    let w = World::new("restore-backup");
    let cookie = [("Cookie", w.admin_cookie.as_str())];
    let (lee, _) = w.add_user("lee", "office", "Lee Office");
    let notes = w.cfg.person_config(&w.admin).workspace_dir.join("notes.txt");
    let write = |text: &str| assert!(matches!(http(w.port, "POST", "/api/files/upload", Some(&json!({"path": "notes.txt", "content": text})), &cookie).0, 200 | 201));
    write("before");
    let (st, run, _) = http(w.port, "POST", "/api/backups/run", Some(&json!({})), &cookie);
    assert_eq!(st, 200, "{run}");
    let name = run["backup"]["filename"].as_str().unwrap().to_string();
    write("after");
    w.add_user("mo", "office", "Mo Office");

    assert!(w.ask(&lee, json!({"kind": "restore_backup"})).unwrap_err().contains("only an administrator"));
    let none = w.ask(&w.admin, json!({"kind": "restore_backup", "backup": "2020-01-01"})).unwrap_err();
    assert!(none.contains("no backup from 2020-01-01") && none.contains("latest"), "a date with no backup lists what there is: {none}");
    let card = w.ask(&w.admin, json!({"kind": "restore_backup", "backup": "last night"})).unwrap();
    assert!(card.contains("waiting for your approval") && card.contains("safety copy"), "{card}");
    let pending = w.pending();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["payload"]["backup"], name.as_str(), "the newest backup, named exactly");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "after", "asking changes nothing");
    assert!(w.can_sign_in("mo"));

    let said = w.answer(pending[0]["id"].as_str().unwrap(), true);
    assert!(said.starts_with("Done.") && said.contains("safety copy"), "{said}");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "before", "the backup's file is back");
    assert!(!w.can_sign_in("mo"), "the running server follows the restored accounts: Mo was made after the backup");
    assert!(w.can_sign_in("lee"));
    assert_eq!(http(w.port, "GET", "/api/decisions", None, &cookie).0, 200, "the administrator who restored is still signed in");
    let record: Value = serde_json::from_slice(&std::fs::read(w.cfg.data_dir.join("watch_restore.json")).unwrap()).unwrap();
    assert!(record["ok"] == true && record["asked"] == true, "Box Health is told: {record}");

    // The safety copy the restore just made is not "the latest backup": it is what "undo" puts back.
    w.ask(&w.admin, json!({"kind": "restore_backup"})).unwrap();
    assert_eq!(w.pending()[0]["payload"]["backup"], name.as_str());
    w.answer(w.pending()[0]["id"].as_str().unwrap(), false);
    w.ask(&w.admin, json!({"kind": "restore_backup", "backup": "undo the restore"})).unwrap();
    let undo = w.pending();
    assert_eq!(undo.len(), 1);
    assert!(undo[0]["payload"]["backup"].as_str().unwrap().starts_with("pre-restore-"), "{}", undo[0]["payload"]);
    assert!(undo[0]["summary"].as_str().unwrap().starts_with("Undo the last restore"), "{}", undo[0]["summary"]);
    assert!(w.answer(undo[0]["id"].as_str().unwrap(), true).starts_with("Done."));
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "after", "undo puts back what the restore replaced");
    assert!(w.can_sign_in("mo"), "and the account the restore removed");
}

#[test]
fn with_several_backups_the_checklist_names_the_others_and_a_time_picks_one() {
    let w = World::new("restore-which");
    let cookie = [("Cookie", w.admin_cookie.as_str())];
    let write = |text: &str| assert!(matches!(http(w.port, "POST", "/api/files/upload", Some(&json!({"path": "notes.txt", "content": text})), &cookie).0, 200 | 201));
    write("one");
    let (_, first, _) = http(w.port, "POST", "/api/backups/run", Some(&json!({})), &cookie);
    let older = first["backup"]["filename"].as_str().unwrap().to_string();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    write("two");
    let (_, second, _) = http(w.port, "POST", "/api/backups/run", Some(&json!({})), &cookie);
    let newer = second["backup"]["filename"].as_str().unwrap().to_string();
    let taken = |name: &str| second["backups"].as_array().unwrap().iter().find(|b| b["name"] == name).unwrap()["created_at_utc"].as_str().unwrap().replace('T', " ").trim_end_matches('Z').to_string();

    let listed = w.ask(&w.admin, json!({"kind": "restore_backup", "backup": "list"})).unwrap_err();
    assert!(listed.contains("nothing was filed") && listed.contains(&taken(&older)) && listed.contains(&taken(&newer)), "asking for the list files nothing and names every backup to the second: {listed}");
    assert!(w.pending().is_empty());

    let card = w.ask(&w.admin, json!({"kind": "restore_backup", "backup": "latest"})).unwrap();
    assert!(card.contains("Other backups") && card.contains(&taken(&older)[..16]), "the checklist names the other backup, so the agent can tell the truth: {card}");
    assert_eq!(w.pending()[0]["payload"]["backup"], newer.as_str());
    w.answer(w.pending()[0]["id"].as_str().unwrap(), false);

    w.ask(&w.admin, json!({"kind": "restore_backup", "backup": taken(&older)})).unwrap();
    assert_eq!(w.pending()[0]["payload"]["backup"], older.as_str(), "a date and time picks that very backup");
}
