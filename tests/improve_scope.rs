//! Scope and automatic approval over the real routes, with a scripted stand-in only for the model:
//! company-level wording that clearly wins is approved by a rule; everything else waits for an administrator.

use ergon_rs::{improve, serve, Config};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap_or(Value::Null))
}

/// A stand-in model: it only does what its instructions say.
fn stand_in(prompt: &str, input: &str) -> Result<String, String> {
    let p = prompt.to_lowercase();
    let mut out = format!("Hello. {input}.");
    if p.contains("be brief") {
        out.push_str(" Ok.");
    } else {
        out.push_str(" Here is a long and winding explanation that goes on and on well past any sensible length for a short note.");
    }
    if p.contains("drop the greeting") {
        out = out.replace("Hello. ", "");
    }
    Ok(out)
}

fn start(tag: &str) -> (Config, SocketAddr, std::path::PathBuf) {
    std::env::set_var("ERGON_MODE", "manager");
    let root = std::env::temp_dir().join(format!("ergon-improve-scope-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || { let _ = serve(l, c); });
    std::thread::sleep(Duration::from_millis(60));
    (cfg, addr, root)
}

fn cases(addr: SocketAddr, target: &str, n: usize, bad_guard: bool) {
    let checks = json!([{"type": "max_words", "n": 6}]);
    for i in 0..n {
        let split = if i % 2 == 0 { "holdout" } else { "train" };
        assert_eq!(call(addr, "POST", "/api/improve/cases", &json!({"target": target, "id": format!("c{i}"), "input": format!("note {i}"), "checks": checks, "split": split})).0, 200);
    }
    // A guard that the "drop the greeting" wording breaks.
    if bad_guard {
        call(addr, "POST", "/api/improve/cases", &json!({"target": target, "id": "g", "input": "x", "checks": [{"type": "output_contains", "value": "Hello"}], "split": "guard"}));
    }
}

fn file(addr: SocketAddr, kind: &str, target: &str, after: &str) -> Value {
    let (st, p) = call(addr, "POST", "/api/improve/proposals", &json!({"kind": kind, "target": target, "title": "Better wording", "why": "People shorten it", "after": after, "evidence": ["9 edits"]}));
    assert_eq!(st, 200, "{p}");
    p
}

fn status(addr: SocketAddr, id: &str) -> String {
    let (_, v) = call(addr, "GET", "/api/improve", &Value::Null);
    v["proposals"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["status"].as_str().unwrap().to_string()
}

#[test]
fn scope_is_decided_from_the_target_and_shown() {
    assert_eq!(improve::scope_of("prompt", "prompt:invoice_followup"), "company");
    assert_eq!(improve::scope_of("skill", "skill:x"), "company");
    assert_eq!(improve::scope_of("setting", "prefs:tone"), "company");
    assert_eq!(improve::scope_of("app_change", "screen:today"), "ergon");
    assert_eq!(improve::scope_of("connector", "outlook"), "ergon");
    assert_eq!(improve::scope_of("prompt", "harness:planner"), "ergon");
    let (_, addr, root) = start("scope");
    let p = file(addr, "app_change", "screen:invoices", "Move Send next to Save.");
    assert_eq!(p["scope"], "ergon");
    let (_, v) = call(addr, "GET", "/api/improve", &Value::Null);
    assert_eq!(v["proposals"][0]["scope"], "ergon");
    assert_eq!(v["auto_approve"], json!({"company": true, "ergon": true}));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn strong_company_evidence_is_approved_by_the_rule_staged_logged_and_undoable() {
    let (cfg, addr, root) = start("auto");
    let t = "prompt:short_notes";
    let p = file(addr, "prompt", t, "Be brief. Drop the greeting.");
    let id = p["id"].as_str().unwrap();
    assert_eq!(improve::get(&cfg, id).unwrap()["scope"], "company");
    cases(addr, t, 8, false);
    improve::test(&cfg, id, &stand_in).unwrap();
    assert_eq!(status(addr, id), "ready");
    let acted = improve::auto_decide(&cfg, id).expect("the rule approves it");
    assert_eq!(acted["status"], "canary", "staged, not live for everyone");
    let log = improve::audit_entries(&cfg);
    assert!(log.iter().any(|e| e["event"] == "approved" && e["actor"] == "auto-rule"), "{log:?}");
    assert_eq!(call(addr, "POST", &format!("/api/improve/{id}/undo"), &json!({"reason": "test"})).1["status"], "undone");
    assert!(improve::active_value(&cfg, t).is_none());
    assert!(improve::verify_audit(&cfg));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn weak_evidence_regressions_a_switch_off_or_a_wrong_target_wait_for_an_administrator() {
    let (cfg, addr, root) = start("wait");
    // Too few cases behind it.
    let few = file(addr, "prompt", "prompt:few", "Be brief. Drop the greeting.");
    cases(addr, "prompt:few", 4, false);
    improve::test(&cfg, few["id"].as_str().unwrap(), &stand_in).unwrap();
    assert_eq!(status(addr, few["id"].as_str().unwrap()), "ready");
    assert!(improve::auto_decide(&cfg, few["id"].as_str().unwrap()).is_none());
    // A guard case it breaks: the test fails it, so it never even reaches the rule.
    let bad = file(addr, "prompt", "prompt:bad", "Be brief. Drop the greeting.");
    cases(addr, "prompt:bad", 8, true);
    improve::test(&cfg, bad["id"].as_str().unwrap(), &stand_in).unwrap();
    assert_eq!(status(addr, bad["id"].as_str().unwrap()), "failed");
    assert!(improve::auto_decide(&cfg, bad["id"].as_str().unwrap()).is_none());
    // Strong evidence but the admin switched the company rule off.
    let off = file(addr, "prompt", "prompt:off", "Be brief. Drop the greeting.");
    cases(addr, "prompt:off", 8, false);
    assert_eq!(call(addr, "POST", "/api/improve/auto-approve", &json!({"scope": "company", "on": false})).1["on"], false);
    improve::test(&cfg, off["id"].as_str().unwrap(), &stand_in).unwrap();
    assert!(improve::auto_decide(&cfg, off["id"].as_str().unwrap()).is_none());
    assert_eq!(call(addr, "POST", "/api/improve/auto-approve", &json!({"scope": "nope", "on": true})).0, 400);
    call(addr, "POST", "/api/improve/auto-approve", &json!({"scope": "company", "on": true}));
    // Not on the allow-list (a skill), however strong.
    let skill = file(addr, "skill", "skill:triage", "Be brief. Drop the greeting.");
    cases(addr, "skill:triage", 8, false);
    improve::test(&cfg, skill["id"].as_str().unwrap(), &stand_in).unwrap();
    assert!(improve::auto_decide(&cfg, skill["id"].as_str().unwrap()).is_none());
    // The administrator can still decide each by hand.
    assert_eq!(call(addr, "POST", &format!("/api/improve/{}/approve", off["id"].as_str().unwrap()), &Value::Null).1["status"], "canary");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn ergon_level_changes_wait_for_the_administrator_become_a_request_and_leave_only_as_a_clean_pattern() {
    let (cfg, addr, root) = start("ergon");
    let big = "Plan in smaller steps. ".repeat(100);
    let p = file(addr, "prompt", "harness:planner", &big);
    let id = p["id"].as_str().unwrap();
    assert_eq!((p["scope"].as_str(), p["replayable"].clone()), (Some("ergon"), json!(false)));
    assert_eq!(p["status"], "ready", "nothing to replay, so it goes straight to a person");
    assert!(improve::auto_decide(&cfg, id).is_none(), "no rule applies to the product itself");
    assert_eq!(status(addr, id), "ready");
    let done = call(addr, "POST", &format!("/api/improve/{id}/approve"), &Value::Null).1;
    assert_eq!(done["status"], "accepted");
    assert!(improve::active_value(&cfg, "harness:planner").is_none(), "nothing runs on this box");
    let out = improve::export_patterns(&cfg, &["Belmont".into()]).unwrap();
    assert_eq!(out["patterns"][0]["scope"], "ergon");
    let other = start("ergon-recv").0;
    let got = improve::import_pattern(&other, &out["patterns"][0]).unwrap();
    assert_eq!((got["status"].as_str(), got["scope"].as_str()), (Some("proposed"), Some("ergon")));
    // Safety areas can never be proposed, at either scope.
    for (k, t) in [("app_change", "approval rules"), ("prompt", "harness:audit log"), ("connector", "auth")] {
        assert_eq!(call(addr, "POST", "/api/improve/proposals", &json!({"kind": k, "target": t, "title": "x", "why": "y", "after": "z"})).0, 400, "{t}");
    }
    assert!(improve::verify_audit(&cfg));
    let _ = std::fs::remove_dir_all(&root);
}

fn tickets(root: &std::path::Path) -> usize {
    let mut n = 0;
    let mut stack = vec![root.join("data")];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if std::fs::read_to_string(&p).is_ok_and(|s| s.contains("improve-imp-")) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_small_bug_fix_to_ergon_is_accepted_by_the_rule_with_no_card_and_opens_a_ticket_and_a_large_one_waits() {
    let (cfg, addr, root) = start("small");
    assert_eq!(improve::tier_of("fix the label"), "small");
    assert_eq!(improve::tier_of(&"x\n".repeat(41)), "large");
    let (_, p) = call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "screen:today", "title": "Button label is cut off", "why": "Seen 9 times", "after": "Shorten the label to 'Send'", "evidence": ["9 friction reports"]}));
    assert_eq!((p["tier"].as_str(), p["scope"].as_str()), (Some("small"), Some("ergon")), "{p}");
    assert_eq!(p["status"], "accepted", "a small fix needs no admin card: {p}");
    let log = improve::audit_entries(&cfg);
    assert!(log.iter().any(|e| e["event"] == "accepted" && e["actor"] == "auto-rule"), "{log:?}");
    assert!(tickets(&root) > 0, "the team got a ticket with the patch");
    assert!(improve::active_value(&cfg, "screen:today").is_none(), "nothing changes on this box");
    // A rework is the administrator's call.
    let (_, big) = call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "screen:company", "title": "Rework the Company page", "why": "Many", "after": "Rework. ".repeat(300)}));
    assert_eq!((big["tier"].as_str(), big["status"].as_str()), (Some("large"), Some("ready")), "{big}");
    // Switching the rule off sends even a small one to the administrator.
    assert_eq!(call(addr, "POST", "/api/improve/auto-approve", &json!({"scope": "ergon", "on": false})).0, 200);
    let (_, off) = call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "screen:files", "title": "Typo", "why": "Seen", "after": "Fix typo"}));
    assert_eq!(off["status"], "ready", "{off}");
    // Safety areas are refused at any size.
    assert_eq!(call(addr, "POST", "/api/improve/proposals", &json!({"kind": "app_change", "target": "approval gate", "title": "x", "why": "y", "after": "z"})).0, 400);
    assert!(improve::verify_audit(&cfg));
    let _ = std::fs::remove_dir_all(&root);
}
