//! The baseline connector, skill and helper library: honest labels, read-only is enforced,
//! and the office skills work. Nothing here touches the network or sends anything.

use ergon_rs::{library::Library, serve, skills, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

fn config(label: &str) -> (PathBuf, Config) {
    let root = std::env::temp_dir().join(format!("ergon-baseline-{}-{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config {
        memory_path: data_dir.join("memory.md"),
        data_dir,
        workspace_dir: root.join("workspace"),
        model_base_url: "http://127.0.0.1:9".to_string(),
        model_id: "test-model".to_string(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    (root, cfg)
}

fn start(cfg: Config) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let _ = serve(listener, cfg);
    });
    std::thread::sleep(Duration::from_millis(40));
    addr
}

fn call(addr: SocketAddr, method: &str, path: &str, body: Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        addr.port(),
        body.len()
    );
    s.write_all(head.as_bytes()).unwrap();
    s.write_all(body.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let payload = text.split("\r\n\r\n").nth(1).unwrap_or("");
    (status, serde_json::from_str(payload).unwrap_or(Value::Null))
}

fn find<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["connections"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap()
}

#[test]
fn connections_are_honest_and_read_only_is_enforced() {
    let (root, cfg) = config("conn");
    let addr = start(cfg);

    let (st, v) = call(addr, "GET", "/api/connections", Value::Null);
    assert_eq!(st, 200);
    let ids: Vec<&str> = v["connections"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["m365", "teams", "google", "slack", "quickbooks", "email", "webhook"]);
    // Defined but not built apps say so and cannot be connected.
    for id in ["slack", "quickbooks"] {
        assert_eq!(find(&v, id)["proof"], "not_yet_proven");
        assert_eq!(find(&v, id)["status"], "not_available");
    }
    assert_eq!(find(&v, "m365")["proof"], "built");
    let send = find(&v, "m365")["tools"].as_array().unwrap().iter().find(|t| t["name"] == "send_mail").unwrap().clone();
    assert!(send["write"] == true && send["needs_approval"] == true);
    // Every tool that writes waits for approval, in every app.
    for c in v["connections"].as_array().unwrap() {
        for t in c["tools"].as_array().unwrap() {
            assert!(t["write"] != true || t["needs_approval"] == true, "{} {}", c["id"], t["name"]);
        }
    }

    // An app nobody signed in to is never asked about: a yes could not deliver anything.
    let send_req = json!({"plugin_id": "outlook-mail", "action": "send_mail", "args": {"to": "a@example.test", "subject": "Hi", "body": "x"}});
    let (st, out) = call(addr, "POST", "/api/plugins/action", send_req.clone());
    assert_ne!(st, 200, "{out}");
    assert!(!out.to_string().contains("parked"), "{out}");

    // Read-only: the same write is refused outright, and a read is not.
    assert_eq!(call(addr, "POST", "/api/connections/access", json!({"id": "m365", "access": "nope"})).0, 400);
    assert_eq!(call(addr, "POST", "/api/connections/access", json!({"id": "m365", "access": "read_only"})).0, 200);
    let (st, out) = call(addr, "POST", "/api/plugins/action", send_req);
    assert_ne!(st, 200, "{out}");
    assert!(out.to_string().contains("read-only"), "{out}");
    let (_, v) = call(addr, "GET", "/api/connections", Value::Null);
    assert_eq!(find(&v, "m365")["access"], "read_only");
    assert_eq!(find(&v, "google")["access"], "read_write");

    // Read-only on every Microsoft app also asks Microsoft for read permissions only.
    call(addr, "POST", "/api/connections/access", json!({"id": "teams", "access": "read_only"}));
    call(addr, "PUT", "/api/plugins/oauth/apps", json!({"provider": "microsoft", "client_id": "app-1", "tenant": "contoso.onmicrosoft.com"}));
    let (_, s) = call(addr, "POST", "/api/plugins/oauth/start", json!({"provider": "microsoft"}));
    let url = s["authorization_url"].as_str().unwrap();
    assert!(url.contains("Mail.Read") && !url.contains("Mail.Send") && !url.contains("ReadWrite"), "{url}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn baseline_items_are_shared_and_marked_by_origin() {
    let (root, cfg) = config("lib");
    let lib = Library::load(&cfg.data_dir);
    for id in ["invoice-follow-ups", "inbox-triager", "reply-drafter", "estimator", "scheduler", "collections-clerk", "meeting-briefer",
               "triage-inbox", "draft-reply", "summarize-thread", "build-estimate", "find-meeting-time", "chase-unpaid-invoices", "meeting-brief",
               "it-onboarder", "access-reviewer", "help-desk", "mail-security-reviewer", "onboard-employee", "offboard-employee",
               "review-access", "check-backups-and-updates", "triage-help-request", "review-suspicious-email"] {
        let it = lib.get(id).unwrap_or_else(|| panic!("missing baseline item {id}"));
        assert_eq!(it.origin(), "baseline");
    }
    // Every task names a helper that exists and fills only fields it declares.
    for it in lib.items.iter().filter(|i| i.kind == "app" && i.author == "ergon") {
        for word in it.template.split("delegate to ").skip(1) {
            let helper = word.split(|c: char| !(c.is_alphanumeric() || c == '-')).next().unwrap();
            assert!(lib.get(helper).is_some(), "{} delegates to missing {helper}", it.id);
        }
        for part in it.template.split('{').skip(1) {
            let f = part.split('}').next().unwrap();
            assert!(it.fields.iter().any(|x| x == f), "{} uses undeclared field {f}", it.id);
        }
    }
    // Proof is honest: only the tested skill says built, nothing IT-related claims more than "not yet proven".
    assert_eq!(ergon_rs::baseline::proof("invoice-follow-ups"), Some("built"));
    assert_eq!(ergon_rs::baseline::proof("onboard-employee"), Some("not_yet_proven"));
    assert_eq!(ergon_rs::baseline::proof("researcher"), None);
    // IT helpers must say they cannot change access themselves.
    for id in ["it-onboarder", "access-reviewer"] {
        assert!(lib.get(id).unwrap().instructions.contains("administrator approves"), "{id}");
    }
    // The skill builds, and an agent's own skill is "learned", an improved baseline item "improved".
    skills::check_script(&cfg, &lib.get("invoice-follow-ups").unwrap().source).unwrap();
    let mut lib = lib;
    lib.publish_skill("Mine", "x", vec![], "pub fn main() { \"ok\" }".to_string(), "alice").unwrap();
    assert_eq!(lib.get("mine").unwrap().origin(), "learned");
    lib.update_item_for_evolution("estimator", "Better instructions.", 2, None).unwrap();
    assert_eq!(lib.get("estimator").unwrap().origin(), "improved");

    // A library saved before the office baseline existed gets it added, keeping what it had.
    let old: Vec<Value> = lib.items.iter().filter(|i| i.id != "estimator" && i.id != "meeting-brief").map(|i| i.to_json()).collect();
    std::fs::write(Library::path(&cfg.data_dir), json!({"items": old}).to_string()).unwrap();
    let merged = Library::load(&cfg.data_dir);
    assert_eq!(merged.get("estimator").unwrap().origin(), "baseline");
    assert!(merged.get("meeting-brief").is_some() && merged.get("mine").is_some());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn invoice_follow_ups_drafts_what_is_overdue_and_sends_nothing() {
    let (root, cfg) = config("invoices");
    std::fs::write(
        cfg.workspace_dir.join("ar.csv"),
        "Invoice,Customer,Email,Due,Amount\n\
         1001,Acme Doors,ap@acme.test,2026-11-30,\"$1,250.50\"\n\
         1002,Birch Co,,2026-10-01,300\n\
         1003,Cedar LLC,c@cedar.test,2026-12-31,99.99\n\
         1004,Dune Inc,d@dune.test,soon,10\n",
    )
    .unwrap();
    let source = Library::load(&cfg.data_dir).get("invoice-follow-ups").unwrap().source;
    let run = |file: &str, today: &str| skills::run_library_skill(&cfg, &source, &[file.to_string(), today.to_string()]);

    assert!(run("ar.csv", "2026-12-06").unwrap().contains("Invoice follow-ups.md"));
    let out = std::fs::read_to_string(cfg.workspace_dir.join("Invoice follow-ups.md")).unwrap();
    assert!(out.contains("2 overdue, $1550.50 outstanding"), "{out}");
    assert!(out.contains("1001 - Acme Doors - $1250.50 - 6 days late") && out.contains("Friendly reminder"), "{out}");
    assert!(out.contains("1002 - Birch Co - $300.00 - 66 days late") && out.contains("Final notice") && out.contains("(no email on file)"), "{out}");
    assert!(!out.contains("Cedar LLC"), "not yet due must be skipped: {out}");
    assert!(out.contains("1004") && out.contains("could not read the due date"), "{out}");
    assert!(out.contains("Nothing has been sent"));

    assert!(run("ar.csv", "tomorrow").unwrap_err().contains("date"));
    assert!(run("missing.csv", "2026-12-06").is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn learn_example_tool_runs_as_shown() {
    let (root, cfg) = config("learn-example");
    std::fs::write(cfg.workspace_dir.join("sales.csv"), "rep,amount\nAna,100.10\nBen,20\nAna,5.25\n").unwrap();
    let out = skills::run_library_skill(&cfg, ergon_rs::tools::LEARN_EXAMPLE, &["sales.csv".into()]).unwrap();
    assert!(out.contains("Total: 125.35") && out.contains("Ana,105.35") && out.contains("from 3 rows"), "{out}");
    assert!(std::fs::read_to_string(cfg.workspace_dir.join("weekly-sales.md")).unwrap().contains("Ben,20"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn learn_rows_example_turns_a_sheet_into_rows_to_type() {
    let (root, cfg) = config("learn-rows");
    std::fs::write(cfg.workspace_dir.join("slip.csv"), "PO,Item,Shipped,Notes\nPO-1,Chair FC-20,120,\nPO-2,Table ST-60,24,2 cartons crushed\n").unwrap();
    let out = skills::run_library_skill(&cfg, ergon_rs::tools::LEARN_EXAMPLE_ROWS, &["slip.csv".into()]).unwrap();
    assert!(out.contains("OK,PO-1,Chair FC-20,120") && out.contains("Damaged,PO-2,Table ST-60,24"), "{out}");
    // A file that cannot be read fails the run; it must not come out as "0 lines".
    assert!(skills::run_library_skill(&cfg, ergon_rs::tools::LEARN_EXAMPLE_ROWS, &["gone.csv".into()]).is_err());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn string_methods_named_in_the_missing_method_hint_exist() {
    let (root, cfg) = config("rune-hint");
    let src = r#"pub fn main() {
        let s = " A,b ".trim();
        let parts = s.split(",").collect::<Vec>();
        let n = "2.5".parse::<f64>().unwrap() + 1.0;
        let i = "3".parse::<i64>().unwrap();
        `${parts[1]} ${s.contains("A")} ${s.starts_with("A")} ${s.ends_with("b")} ${s.replace(",", ";")} ${s.to_lowercase()} ${s.to_uppercase()} ${s.len()} ${n} ${i}`
    }"#;
    let out = skills::run_library_skill(&cfg, src, &[]).unwrap();
    assert_eq!(out, "b true true true A;b a,b A,B 3 3.5 3");
    let err = skills::run_library_skill(&cfg, r#"pub fn main() { "x".trim_start_matches("x") }"#, &[]).unwrap_err();
    assert!(err.contains("that method does not exist"), "{err}");
    // A host function only borrows what it is given: the text is still there after writing it.
    let kept = skills::run_library_skill(&cfg, "pub fn main() { let t = `x`; host_workspace_write(\"a.txt\", t); t }", &[]);
    assert_eq!(kept.as_deref(), Ok("x"));
    let err = skills::run_library_skill(&cfg, "pub fn main() {\n    let x = 1 2\n}", &[]).unwrap_err();
    assert!(err.contains("line 2") && err.contains("in `let x = 1 2`"), "{err}");
    let err = skills::run_library_skill(&cfg, "pub fn main() { let n = \"2\".parse::<f64>() * 2.0; `${n}` }", &[]).unwrap_err();
    assert!(err.contains(".unwrap_or(0.0)"), "{err}");
    let err = skills::run_library_skill(&cfg, "fn run() { `x` }", &[]).unwrap_err();
    assert!(err.contains("pub fn main("), "{err}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_tool_runs_other_library_tools_so_steps_compose_into_a_workflow() {
    let (root, cfg) = config("compose");
    std::fs::write(cfg.workspace_dir.join("sales.csv"), "rep,amount\nAna,100.10\nBen,20\nAna,5.25\n").unwrap();
    let mut lib = Library::load(&cfg.data_dir);
    let step = lib.publish_skill("Weekly sales", "x", vec!["path".into()], ergon_rs::tools::LEARN_EXAMPLE.to_string(), "alice").unwrap();
    let shout = lib.publish_skill("Shout", "x", vec!["text".into()], "pub fn main(t) { t.to_uppercase() }".to_string(), "alice").unwrap();
    lib.save(&cfg.data_dir);
    let day = format!(
        r#"pub fn main(path) {{
            let report = host_run_tool("{}", [path]);
            if report.starts_with("error") {{ return report; }}
            let loud = host_run_tool("{}", ["done"]);
            `${{loud}}: ${{report.len() > 0}}`
        }}"#,
        step.id, shout.id
    );
    assert_eq!(skills::run_library_skill(&cfg, &day, &["sales.csv".into()]).unwrap(), "DONE: true");
    assert!(std::fs::read_to_string(cfg.workspace_dir.join("weekly-sales.md")).unwrap().contains("Total: 125.35"));
    let err = skills::run_library_skill(&cfg, r#"pub fn main() { host_run_tool("nope", []) }"#, &[]).unwrap_err();
    assert!(err.contains("no library tool with id 'nope'"), "{err}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_coworker_is_pointed_at_the_tool_a_colleague_taught() {
    let (root, cfg) = config("coworker-finds");
    let mut lib = Library::load(&cfg.data_dir);
    lib.publish_tool("month-end-billable-invoices", "Totals billable hours per client and drafts an invoice per client", vec!["path".into()], "pub fn main(path) { path }".into(), vec![], Value::Null, "pat").unwrap();
    lib.save(&cfg.data_dir);
    assert_eq!(lib.search("billable hours invoices")[0].name, "month-end-billable-invoices", "searched in the person's own words");
    let prompt = ergon_rs::system_prompt_for_thread(&cfg, &[], "t1", Some("Can you do the month end invoices from the billable hours sheet?"));
    assert!(prompt.contains("MAY ALREADY DO THIS TASK") && prompt.contains("month-end-billable-invoices"), "the coworker's prompt names it");
    let unrelated = ergon_rs::system_prompt_for_thread(&cfg, &[], "t2", Some("Book a flight to Denver for Thursday"));
    assert!(!unrelated.contains("MAY ALREADY DO THIS TASK"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_tool_that_could_not_read_a_file_says_so_in_its_result() {
    let (root, cfg) = config("unread");
    std::fs::write(cfg.workspace_dir.join("a.csv"), "x").unwrap();
    // The script swallows the read error, the way a model's script often does.
    let src = r#"pub fn main() { let a = host_workspace_read("a.csv"); let b = host_workspace_read("missing.csv"); `${a.len()} ${b.len() > 0}` }"#;
    let out = skills::run_library_skill(&cfg, src, &[]).unwrap();
    assert!(out.starts_with("1 true") && out.contains("Could not read: missing.csv"), "{out}");
    let fine = skills::run_library_skill(&cfg, r#"pub fn main() { host_workspace_read("a.csv") }"#, &[]).unwrap();
    assert_eq!(fine, "x");
    // The table reader, which taught tools use for spreadsheets, on a half-downloaded one.
    std::fs::write(cfg.workspace_dir.join("bad.xlsx"), b"PK\x03\x04 half a file").unwrap();
    let out = skills::run_library_skill(&cfg, r#"pub fn main() { let t = host_query_table("{\"path\":\"bad.xlsx\"}"); `${t.len() > 0}` }"#, &[]).unwrap();
    assert!(out.contains("Could not read: bad.xlsx"), "{out}");
    // The error says what to do, so the agent does not go on renaming the file to get it open.
    let err = skills::run_library_skill(&cfg, r#"pub fn main() { host_workspace_read("bad.xlsx") }"#, &[]).unwrap_err();
    assert!(err.contains("another copy is needed"), "{err}");
    // A wrong column is the script's mistake, not an unread file.
    std::fs::write(cfg.workspace_dir.join("t.csv"), "x\n1\n").unwrap();
    let out = skills::run_library_skill(&cfg, r#"pub fn main() { let t = host_query_table("{\"path\":\"t.csv\",\"group_by\":[\"nope\"]}"); `got ${t}` }"#, &[]).unwrap();
    assert!(out.starts_with("got error:") && !out.contains("Could not read"), "{out}");
    // Called with no file name at all: there is no file to name.
    let out = skills::run_library_skill(&cfg, r#"pub fn main() { let a = host_workspace_read(""); `got ${a.len() > 0}` }"#, &[]).unwrap();
    assert!(out == "got true", "{out}");
    // A tool run as a step of a bigger one: the bigger one says it too, even when it drops the step's text.
    let mut lib = Library::load(&cfg.data_dir);
    let step = lib.publish_skill("Step", "x", vec![], r#"pub fn main() { host_workspace_read("gone.csv") }"#.to_string(), "alice").unwrap();
    lib.save(&cfg.data_dir);
    let whole = format!(r#"pub fn main() {{ let _ = host_run_tool("{}", []); `done` }}"#, step.id);
    let out = skills::run_library_skill(&cfg, &whole, &[]).unwrap();
    assert!(out.starts_with("done") && out.contains("Could not read: gone.csv"), "{out}");
    let _ = std::fs::remove_dir_all(root);
}
