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
        std::env::remove_var("ERGON_MAIL_SEND");
        let root: PathBuf = std::env::temp_dir().join(format!("ergon-it-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config {
            data_dir: root.join("data"),
            workspace_dir: root.join("data/workspace"),
            memory_path: root.join("data/memory.md"),
            model_base_url: "http://127.0.0.1:9/v1".into(),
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
