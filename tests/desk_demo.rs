//! Proof for the office desk: automatic estimating (draft and auto-send modes,
//! contract amendment, estimator sign-off) and company-wide mail routing with
//! per-person visibility. Mail leaves over real TCP SMTP to a loopback server
//! that records the wire messages. Set ERGON_DESK_TRANSCRIPT=<file> to write
//! the run as a readable transcript.

use ergon_rs::desk::{estimating, mail, Mail};
use ergon_rs::{serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Inbox = Arc<Mutex<Vec<String>>>;

fn smtp_server() -> (SocketAddr, Inbox) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Inbox = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let g = g.clone();
            std::thread::spawn(move || {
                let mut w = st.try_clone().unwrap();
                let mut r = BufReader::new(st);
                let _ = w.write_all(b"220 mock ESMTP\r\n");
                let (mut line, mut msg) = (String::new(), String::new());
                loop {
                    line.clear();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let up = line.trim_end().to_ascii_uppercase();
                    if up.starts_with("EHLO") || up.starts_with("HELO") {
                        let _ = w.write_all(b"250-mock\r\n250 AUTH PLAIN LOGIN\r\n");
                    } else if up.starts_with("AUTH") {
                        let _ = w.write_all(b"235 ok\r\n");
                    } else if up == "DATA" {
                        let _ = w.write_all(b"354 go\r\n");
                        msg.clear();
                        loop {
                            let mut d = String::new();
                            if r.read_line(&mut d).unwrap_or(0) == 0 || d == ".\r\n" {
                                break;
                            }
                            msg.push_str(&d);
                        }
                        g.lock().unwrap().push(msg.clone());
                        let _ = w.write_all(b"250 queued\r\n");
                    } else if up == "QUIT" {
                        let _ = w.write_all(b"221 bye\r\n");
                        break;
                    } else {
                        let _ = w.write_all(b"250 ok\r\n");
                    }
                }
            });
        }
    });
    (addr, got)
}

fn call(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

struct Desk {
    addr: SocketAddr,
    smtp: Inbox,
    root: PathBuf,
    cfg: Config,
    log: Vec<String>,
    _policy: tripwire::ScopedLocalPolicy,
}

impl Desk {
    fn new(name: &str) -> Desk {
        // Sending is off by default on every server; these tests only ever reach the loopback mailbox below.
        std::env::set_var("ERGON_MAIL_SEND", "on");
        let root = std::env::temp_dir().join(format!("ergon-desk-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config {
            data_dir: root.join("data"),
            workspace_dir: root.join("workspace"),
            memory_path: root.join("data/memory.md"),
            model_base_url: "http://127.0.0.1:9".into(),
            model_id: "offline".into(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let c = cfg.clone();
        std::thread::spawn(move || {
            let _ = serve(l, c);
        });
        std::thread::sleep(Duration::from_millis(60));
        let (smtp_addr, smtp) = smtp_server();
        let mut d = Desk { addr, smtp, root, cfg, log: vec![], _policy: policy };
        let (st, _) = call(addr, "POST", "/api/desk/demo/seed", &json!({"smtp": {"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"}}));
        assert_eq!(st, 201);
        if name == "auto" {
            // Auto-send is an explicit admin switch; seeded desks start on draft.
            let (st, _) = call(addr, "POST", "/api/desk/estimating/mode", &json!({"mode": "auto", "confirm": true}));
            assert_eq!(st, 200);
        }
        d.note("Seeded 5 employees, shared directory, price book, 2 contracts, 2 connectors (held / auto-send).");
        d
    }
    fn note(&mut self, s: &str) {
        self.log.push(s.to_string());
    }
    fn mail_in(&mut self, from: &str, to: &str, subject: &str, body: &str) -> Value {
        let (st, v) = call(self.addr, "POST", "/api/desk/inbound", &json!({"from": from, "to": to, "subject": subject, "body": body}));
        assert_eq!(st, 201, "{v}");
        self.note(&format!("\nINBOUND  {from} -> {to}\n  Subject: {subject}\n  {}", body.replace('\n', "\n  ")));
        v
    }
    fn act_as(&self, id: &str) {
        assert_eq!(call(self.addr, "POST", "/api/active-person", &json!({"id": id})).0, 200);
    }
    fn decisions(&self, who: &str) -> Vec<Value> {
        self.act_as(who);
        call(self.addr, "GET", "/api/decisions", &Value::Null).1["decisions"].as_array().cloned().unwrap_or_default()
    }
    fn settle(&mut self, who: &str, kind: &str, approve: bool) -> Value {
        let d = self.decisions(who).into_iter().find(|d| d["kind"] == kind && d["status"] == "pending").unwrap_or_else(|| panic!("no pending {kind} for {who}"));
        let (st, v) = call(self.addr, "POST", &format!("/api/decisions/{}/{}", d["id"].as_str().unwrap(), if approve { "approve" } else { "deny" }), &Value::Null);
        assert_eq!(st, 200, "{v}");
        self.note(&format!("  {who} {} '{}' -> {}", if approve { "APPROVED" } else { "DENIED" }, d["summary"].as_str().unwrap(), v["outcome"].as_str().unwrap_or("")));
        v
    }
    fn sent(&self) -> Vec<String> {
        self.smtp.lock().unwrap().clone()
    }
    fn view(&self, who: &str) -> Vec<Value> {
        call(self.addr, "GET", &format!("/api/desk/mail?as={who}"), &Value::Null).1["mail"].as_array().cloned().unwrap_or_default()
    }
    fn estimates(&self) -> Value {
        call(self.addr, "GET", "/api/desk/estimates", &Value::Null).1
    }
    fn finish(&self, name: &str) {
        if let Ok(path) = std::env::var("ERGON_DESK_TRANSCRIPT") {
            let mut out = std::fs::read_to_string(&path).unwrap_or_default();
            out += &format!("\n=== {name} ===\n{}\n", self.log.join("\n"));
            let _ = std::fs::write(path, out);
        }
    }
}
impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const KAREN: &str = "kdoyle@maplegrove-schools.example";
const REQ: &str = "Hi Joe,\n\nWe need to change the chairs from 120 to 150 and add 2 more shelving units for the library. How much would that cost?\n\nThanks,\nKaren";

#[test]
fn estimate_math_is_exact_in_cents() {
    let book = estimating::demo_price_book();
    let contract = json!({"total_cents": 2_108_000, "lines": [{"sku": "CH-STK", "qty": 120}, {"sku": "SH-LIB", "qty": 14}]});
    let (ch, _) = estimating::parse_changes(&book, "change the chairs from 120 to 150 and add 2 more shelving units");
    let e = estimating::estimate(&book, &contract, &ch).unwrap();
    // 30 chairs at $68.00 less 3% volume discount = $1,978.80; 2 shelving at $580.00 = $1,160.00
    assert_eq!(e["lines"][0]["amount_cents"], 197_880);
    assert_eq!(e["lines"][1]["amount_cents"], 116_000);
    assert_eq!(e["subtotal_cents"], 313_880);
    assert_eq!(e["fee_cents"], 7_500); // 2% = $62.78, floor $75.00
    assert_eq!(e["new_total_cents"], 2_108_000 + 313_880 + 7_500);
    // Removal: credit minus 10% restocking on the unit price.
    let (rm, _) = estimating::parse_changes(&book, "please remove 10 chairs");
    let e = estimating::estimate(&book, &contract, &rm).unwrap();
    assert_eq!(e["lines"][0]["amount_cents"], -(68_000 - 6_800));
}

#[test]
fn parser_reads_real_phrasing_and_refuses_to_guess() {
    let book = estimating::demo_price_book();
    let p = |t: &str| estimating::parse_changes(&book, t);
    assert_eq!(p("Can we bump the chairs up to 150?").0, vec![("CH-STK".into(), estimating::Op::Set, 150)]);
    assert_eq!(p("add 20 additional student desks please").0, vec![("DK-ADJ".into(), estimating::Op::Add, 20)]);
    assert_eq!(p("we want 15 fewer chairs").0, vec![("CH-STK".into(), estimating::Op::Remove, 15)]);
    assert_eq!(p("reduce chairs by 12").0, vec![("CH-STK".into(), estimating::Op::Remove, 12)]);
    // A quantity with no direction is not guessed.
    let (found, unresolved) = p("we need 40 chairs");
    assert!(found.is_empty() && unresolved == vec!["Stackable classroom chair".to_string()]);
    assert!(p("what colours do you have?").0.is_empty());
    // "50%" is not 50 desks: left for the model, which works it out from the order.
    for t in ["please increase the desks by 50%", "up the student desks by 50 percent"] {
        let (found, unresolved) = p(t);
        assert!(found.is_empty() && unresolved == vec!["Adjustable student desk".to_string()], "{t}");
    }
}

#[test]
fn draft_mode_estimate_to_signed_off_contract() {
    let mut d = Desk::new("draft");
    // Karen emails Joe (an account exec); Joe's agent sees it is estimating work.
    let v = d.mail_in(KAREN, "joe@demo-furnishings.example", "Change request: library order", REQ);
    assert_eq!(v["routing"]["action"], "routed");
    assert_eq!(v["routing"]["owner"], "dana-whitfield");
    assert_eq!(v["estimating"]["status"], "reply_held");
    d.note(&format!("  -> ROUTED to Dana: {}\n  -> DRAFT reply held for approval:\n{}", v["routing"]["reason"].as_str().unwrap(), v["estimating"]["reply"]["body"].as_str().unwrap()));
    assert!(d.sent().is_empty(), "draft mode must not send before approval");
    assert!(v["estimating"]["reply"]["body"].as_str().unwrap().contains("$3,213.80"));

    // Dana approves the draft: only now does it leave over SMTP.
    d.settle("dana-whitfield", "connector_delivery", true);
    assert_eq!(d.sent().len(), 1);
    assert!(d.sent()[0].contains("To: kdoyle@maplegrove-schools.example") && d.sent()[0].contains("[EST-0001]"));
    assert_eq!(d.estimates()["cases"][0]["status"], "reply_sent");

    // Karen says yes: contract amended, sent with attachment, one sign-off waits for Dana.
    let r = d.mail_in(KAREN, "dana@demo-furnishings.example", "Re: Change request: library order [EST-0001]", "Approved, please go ahead.");
    assert_eq!(r["case"]["status"], "amended");
    // Draft mode: the amended contract is held for Dana like every other reply.
    assert_eq!(d.sent().len(), 1, "draft mode must not auto-send the amendment");
    d.settle("dana-whitfield", "connector_delivery", true);
    assert_eq!(d.sent().len(), 2);
    assert!(d.sent()[1].contains("Amended contract C-2026-0412 v2") && d.sent()[1].contains("filename=\"C-2026-0412-v2.md\""));
    let c = &d.estimates()["contracts"]["C-2026-0412"];
    assert_eq!((c["version"].clone(), c["status"].clone(), c["total_cents"].clone()), (json!(2), json!("issued"), json!(2_108_000 + 313_880 + 7_500)));
    d.settle("dana-whitfield", "estimate_signoff", true);
    assert_eq!(d.estimates()["contracts"]["C-2026-0412"]["status"], "verified");
    assert_eq!(d.estimates()["cases"][0]["status"], "verified");
    d.finish("Estimating, draft mode (reply held for approval)");
}

#[test]
fn auto_mode_sends_immediately_and_deny_voids_the_amendment() {
    let mut d = Desk::new("auto");
    let v = d.mail_in("treyes@westbrook-athletics.example", "dana@demo-furnishings.example", "Change request: gym bleachers", "Hi Dana, can we add 1 more bleacher section to the gym job? How much would it be?");
    assert_eq!(v["estimating"]["status"], "reply_sent", "{v}");
    assert_eq!(d.sent().len(), 1, "auto mode sends without approval");
    d.note(&format!("  -> AUTO-SENT reply:\n{}", v["estimating"]["reply"]["body"].as_str().unwrap()));
    d.mail_in("treyes@westbrook-athletics.example", "dana@demo-furnishings.example", "Re: Change request: gym bleachers [EST-0001]", "Sounds good, proceed.");
    assert_eq!(d.sent().len(), 2);
    let before = 8_175_000;
    assert!(d.estimates()["contracts"]["C-2026-0377"]["total_cents"].as_i64().unwrap() > before);
    // The estimator denies at the end: contract returns to its earlier terms, a retraction waits for approval.
    d.settle("dana-whitfield", "estimate_signoff", false);
    let c = &d.estimates()["contracts"]["C-2026-0377"];
    assert_eq!((c["status"].clone(), c["total_cents"].clone(), c["lines"][0]["qty"].clone()), (json!("reverted"), json!(before), json!(5)));
    assert_eq!(d.sent().len(), 2, "retraction is held, not sent");
    assert!(d.decisions("dana-whitfield").iter().any(|x| x["kind"] == "connector_delivery" && x["status"] == "pending"));
    d.finish("Estimating, auto-send mode (estimator denies at the end)");
}

#[test]
fn unclear_requests_ask_a_human_instead_of_guessing_a_price() {
    let mut d = Desk::new("unclear");
    let v = d.mail_in(KAREN, "dana@demo-furnishings.example", "Change request: more chairs", "Hi Dana, we need 40 chairs for the library. How much?");
    assert_eq!(v["estimating"]["status"], "needs_review");
    assert!(d.sent().is_empty(), "no price may be auto-sent for an unclear request");
    assert_eq!(v["estimating"]["estimate"], Value::Null);
    let v = d.mail_in("someone@unknown.example", "dana@demo-furnishings.example", "Change request", "Add 5 more desks. How much?");
    assert_eq!(v["estimating"]["status"], "needs_review");
    assert!(d.sent().is_empty());
    d.finish("Estimating, unclear requests are held, never auto-priced");
}

#[test]
fn wrong_inbox_mail_is_routed_and_everyone_sees_only_what_they_need() {
    let mut d = Desk::new("routing");
    let a = d.mail_in("principal@oakridge-elem.example", "joe@demo-furnishings.example", "Install date for library shelving", "Hi Joe, can your crew install the shelving the week of Jan 12? Site access is through the loading dock and the elevator is reserved Tuesday.\n\nThanks,\nPat");
    assert_eq!((a["routing"]["action"].clone(), a["routing"]["owner"].clone()), (json!("routed"), json!("sasha-petrov")));
    d.note(&format!("  -> {}", a["routing"]["reason"].as_str().unwrap()));
    let b = d.mail_in("ap@riverton-ps.example", "marcus@demo-furnishings.example", "Invoice 4471 is past due", "Hello, our records show invoice 4471 unpaid. Please send a remittance advice.");
    assert_eq!(b["routing"]["owner"], "lena-ortiz");
    d.note(&format!("  -> {}", b["routing"]["reason"].as_str().unwrap()));
    let c = d.mail_in("carrier@northeast-freight.example", "lena@demo-furnishings.example", "Pallets arrived damaged at the dock", "Two pallets of shelving arrived damaged. Bill of lading attached.");
    assert_eq!(c["routing"]["owner"], "marcus-bell");
    d.note(&format!("  -> {}", c["routing"]["reason"].as_str().unwrap()));
    // Correctly addressed mail stays put.
    let e = d.mail_in("bids@town-of-eastford.example", "joe@demo-furnishings.example", "New project: bid opening Dec 18", "We would like you to bid on the new town hall project. Bid opening is Dec 18.");
    assert_eq!((e["routing"]["action"].clone(), e["routing"]["owner"].clone()), (json!("kept"), json!("joe-marino")));
    // Nothing points anywhere: stays with the recipient, not guessed.
    let f = d.mail_in("pat@example.com", "joe@demo-furnishings.example", "Quick question", "Can you call me back?");
    assert_eq!(f["routing"]["action"], "kept");
    // Shared concern: Sasha keeps it, Lena gets a heads-up only.
    let g = d.mail_in("principal@oakridge-elem.example", "sasha@demo-furnishings.example", "Invoice question: installation crew charges", "Why does the invoice list four crew days?");
    assert_eq!((g["routing"]["owner"].clone(), g["routing"]["fyi"].clone()), (json!("sasha-petrov"), json!(["lena-ortiz"])));

    // Visibility.
    let ids = |who: &str| d.view(who).iter().map(|m| m["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(ids("sasha-petrov"), vec!["M-0001", "M-0006"]); // owns both
    assert_eq!(ids("joe-marino"), vec!["M-0001", "M-0004", "M-0005"]); // original recipient, own mail
    assert_eq!(ids("lena-ortiz"), vec!["M-0002", "M-0003", "M-0006"]);
    assert!(!ids("dana-whitfield").iter().any(|_| true), "Dana has no part in any of these");
    let heads_up = d.view("lena-ortiz").into_iter().find(|m| m["id"] == "M-0006").unwrap();
    assert_eq!(heads_up["access"], "heads-up");
    assert!(heads_up.get("body").is_none() && !heads_up.to_string().contains("four crew days"));
    // Only admins can audit the whole log.
    let (_, all) = call(d.addr, "GET", "/api/desk/mail?view=audit", &Value::Null);
    assert_eq!(all["mail"].as_array().unwrap().len(), 6);
    d.finish("Company-wide mail routing and visibility");
}

#[test]
fn a_routed_mail_is_never_routed_twice() {
    let d = Desk::new("hops");
    let m = Mail { from: "x@example.com".into(), to: "sasha@demo-furnishings.example".into(), subject: "Invoice for installation".into(), body: String::new() };
    let first = mail::route(&d.cfg, &m, 1).unwrap();
    assert_eq!(first["action"], "kept");
}

#[test]
fn auto_send_is_off_by_default_and_needs_an_explicit_confirmed_switch() {
    let mut d = Desk::new("guard");
    // A caller asking for auto-send in the mail itself changes nothing: the reply is held.
    let (st, v) = call(d.addr, "POST", "/api/desk/inbound", &json!({"from": KAREN, "to": "joe@demo-furnishings.example", "subject": "Change request", "body": REQ, "mode": "auto"}));
    assert_eq!(st, 201, "{v}");
    assert_eq!(v["estimating"]["mode"], "draft");
    assert!(d.sent().is_empty(), "nothing may leave before approval");
    // Switching needs a valid mode and an explicit confirm.
    assert_eq!(call(d.addr, "POST", "/api/desk/estimating/mode", &json!({"mode": "auto"})).0, 400);
    assert_eq!(call(d.addr, "POST", "/api/desk/estimating/mode", &json!({"mode": "yolo", "confirm": true})).0, 400);
    assert_eq!(d.estimates()["config"]["default_mode"], "draft");
    let (st, v) = call(d.addr, "POST", "/api/desk/estimating/mode", &json!({"mode": "auto", "confirm": true}));
    assert_eq!((st, v["default_mode"].clone()), (200, json!("auto")));
    d.note("Auto-send stays off until an admin confirms it.");
}

#[test]
fn signed_off_contract_becomes_an_order_each_owner_finishes() {
    let mut d = Desk::new("orders");
    d.mail_in(KAREN, "joe@demo-furnishings.example", "Change request: library order", REQ);
    d.settle("dana-whitfield", "connector_delivery", true);
    d.mail_in(KAREN, "dana@demo-furnishings.example", "Re: Change request: library order [EST-0001]", "Approved, please go ahead.");
    let sent = d.sent().len();
    let v = d.settle("dana-whitfield", "estimate_signoff", true);
    assert!(v["outcome"].as_str().unwrap().contains("ORD-C-2026-0412"), "{v}");

    // The warehouse, installation and billing owners each get one card in plain words.
    let task = |d: &Desk, who: &str| d.decisions(who).into_iter().find(|x| x["kind"] == "order_task" && x["status"] == "pending");
    let w = task(&d, "marcus-bell").expect("warehouse card");
    let texts = |t: &Value| t["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap().to_string()).collect::<Vec<_>>().join(" | ");
    assert!(texts(&w).contains("Stackable") || texts(&w).contains("chair"), "{}", texts(&w));
    assert!(texts(&w).contains("Maple Grove"));
    assert!(texts(&task(&d, "sasha-petrov").unwrap()).contains("needs installing"));
    assert!(texts(&task(&d, "lena-ortiz").unwrap()).contains("Invoice Maple Grove"));
    assert_eq!(d.sent().len(), sent, "an order never emails anyone");
    assert_eq!(call(d.addr, "GET", "/api/desk/orders", &Value::Null).1["orders"][0]["status"], "open");

    // A problem reaches the estimator; the others finish; the order completes only when all are done.
    d.settle("sasha-petrov", "order_task", false);
    assert!(d.decisions("dana-whitfield").iter().any(|x| x["kind"] == "order_note" && x["status"] == "pending"));
    assert_eq!(call(d.addr, "GET", "/api/desk/orders", &Value::Null).1["orders"][0]["status"], "blocked");
    d.settle("marcus-bell", "order_task", true);
    d.settle("lena-ortiz", "order_task", true);
    assert_ne!(call(d.addr, "GET", "/api/desk/orders", &Value::Null).1["orders"][0]["status"], "complete");
    d.finish("Estimate to order handoff");
}

#[test]
fn a_real_company_sets_up_estimating_without_demo_data() {
    std::env::set_var("ERGON_MAIL_SEND", "on");
    let root = std::env::temp_dir().join(format!("ergon-desk-{}-setup", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let _policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let c = cfg.clone();
    std::thread::spawn(move || {
        let _ = serve(l, c);
    });
    std::thread::sleep(Duration::from_millis(60));

    // People arrive the way the People page adds them: in the directory, nothing else filled in.
    mail::set_directory(&cfg, &json!([
        {"id": "ana-cruz", "name": "Ana Cruz", "role": "Office", "email": "ana@example.test", "area": "", "duties": []},
        {"id": "bo-lee", "name": "Bo Lee", "role": "Installer", "email": "bo@example.test", "area": "", "duties": []}
    ]))
    .unwrap();
    assert_eq!(call(addr, "POST", "/api/desk/handles", &json!({"id": "nobody", "duties": "install"})).0, 400);
    let (st, bo) = call(addr, "POST", "/api/desk/handles", &json!({"id": "bo-lee", "area": "Installs", "duties": "Install, crew, delivery window"}));
    assert_eq!(st, 200, "{bo}");
    assert_eq!(bo["duties"], json!(["install", "crew", "delivery window"]));

    // Price list typed (or pasted) by a person, thousands commas and all.
    let prices = "Task chair, $390, 0, office chair / chair\nBleacher section, $14,250, $2,100.50, bleachers";
    assert_eq!(call(addr, "POST", "/api/desk/setup", &json!({"estimator": "ghost", "prices": prices})).0, 400);
    let (st, v) = call(addr, "POST", "/api/desk/setup", &json!({"estimator": "ana-cruz", "signature": "Ana Cruz", "prices": prices, "change_fee_pct": 2, "restock_pct": 10}));
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["sending"], false);
    assert!(v["prices"].as_str().unwrap().contains("Bleacher section, 14250, 2100.50, bleachers"), "{v}");
    let items = estimating::parse_price_lines(prices).unwrap();
    assert_eq!((items[1]["unit_cents"].as_i64(), items[1]["install_cents"].as_i64()), (Some(1_425_000), Some(210_050)));
    assert!(estimating::parse_price_lines("Chair, cheap").unwrap_err().contains("Line 1"));

    // A customer's job, then their change email is priced and drafted for a person to send.
    let job = json!({"customer": "Harbor Dental", "contact": "Kim Park", "contact_email": "Kim@Harbor.example", "project": "Lobby", "items": "12 task chairs"});
    let (st, c) = call(addr, "POST", "/api/desk/contracts", &job);
    assert_eq!(st, 201, "{c}");
    assert_eq!(c["total_cents"], 468_000);
    assert_eq!(call(addr, "POST", "/api/desk/contracts", &job).0, 400, "one job per customer email");
    assert_eq!(call(addr, "POST", "/api/desk/contracts", &json!({"customer": "X", "contact_email": "x@y.test", "items": "some sofas"})).0, 400);
    let (st, r) = call(addr, "POST", "/api/desk/inbound", &json!({"from": "kim@harbor.example", "to": "ana@example.test", "subject": "Lobby chairs", "body": "Could we add 3 more task chairs?"}));
    assert_eq!(st, 201, "{r}");
    let case = &call(addr, "GET", "/api/desk/estimates", &Value::Null).1["cases"][0];
    assert_eq!(case["status"], "reply_ready", "{case}");
    assert_eq!(case["estimate"]["total_change_cents"], 3 * 39_000 + 2_340);
    assert!(case["reply"]["body"].as_str().unwrap().contains("Ana Cruz"));
    assert!(case["reply"]["body"].as_str().unwrap().contains("change request on Lobby."), "{case}");

    // Mail about installs goes to the person who handles installs.
    let (_, m) = call(addr, "POST", "/api/desk/inbound", &json!({"from": "gc@site.test", "to": "ana@example.test", "subject": "Install crew delivery window", "body": "When does the crew arrive?"}));
    assert_eq!(m["routing"]["owner"], "bo-lee", "{m}");

    // An item on a live job can't vanish from the price list.
    let (st, e) = call(addr, "POST", "/api/desk/setup", &json!({"estimator": "ana-cruz", "prices": "Bleacher section, 14250"}));
    assert_eq!(st, 400);
    assert!(e.to_string().contains("Harbor Dental"), "{e}");

    // Connect the sending mailbox: the next reply waits for approval instead.
    let (smtp_addr, _inbox) = smtp_server();
    let smtp = json!({"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "u", "password": "p", "from": "ana@example.test"});
    let (st, v) = call(addr, "POST", "/api/desk/setup", &json!({"estimator": "ana-cruz", "smtp": smtp}));
    assert_eq!(st, 200, "{v}");
    assert_eq!((v["sending"].as_bool(), v["signature"].as_str()), (Some(true), Some("Ana Cruz")));
    call(addr, "POST", "/api/desk/inbound", &json!({"from": "kim@harbor.example", "to": "ana@example.test", "subject": "One more", "body": "Please add 1 more task chair."}));
    let cases = call(addr, "GET", "/api/desk/estimates", &Value::Null).1["cases"].clone();
    assert_eq!(cases[1]["status"], "reply_held", "{cases}");
    let _ = std::fs::remove_dir_all(&root);
}
