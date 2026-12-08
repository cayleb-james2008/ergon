//! Proof for change requests end to end: a customer's change (read by the parser, or by the model when the
//! words are unusual) becomes ONE card for the estimator. Nothing reaches the manufacturer's page, the contract or
//! the customer before the yes; one yes files the change, updates the quote and sends the reply, in that order.
//! The manufacturer's page is the real stand-in (scripts/mock_portal.py); mail goes over real SMTP to a loopback box.

use ergon_rs::{serve, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn http(addr: SocketAddr, method: &str, path: &str, body: &Value) -> (u16, Value) {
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

/// A tiny server: `reply` decides each response from the request text.
fn serve_with(mut reply: impl FnMut(&str) -> String + Send + 'static) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let mut b = vec![0; len];
            let _ = r.read_exact(&mut b);
            let out = reply(&String::from_utf8_lossy(&b));
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    addr
}

fn smtp_server() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let got: Arc<Mutex<Vec<String>>> = Arc::default();
    let g = got.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let g = g.clone();
            std::thread::spawn(move || {
                let mut w = st.try_clone().unwrap();
                let mut r = BufReader::new(st);
                let _ = w.write_all(b"220 mock\r\n");
                let mut line = String::new();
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
                        let mut msg = String::new();
                        loop {
                            let mut d = String::new();
                            if r.read_line(&mut d).unwrap_or(0) == 0 || d == ".\r\n" {
                                break;
                            }
                            msg += &d;
                        }
                        g.lock().unwrap().push(msg);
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

struct Desk {
    app: SocketAddr,
    portal: SocketAddr,
    portal_proc: std::process::Child,
    mail: Arc<Mutex<Vec<String>>>,
    /// The start of each model call's instructions, in order.
    calls: Arc<Mutex<Vec<String>>>,
    root: std::path::PathBuf,
    _policy: tripwire::ScopedLocalPolicy,
}

impl Desk {
    /// A desk with change packets on. The model answers by what the email says: "instead of" gets a set, "40 chairs" gets a question.
    fn new(name: &str) -> Desk {
        Desk::with(name, true)
    }
    /// `filing` false is a desk that only quotes: the reply is held, and the customer answers it by mail.
    fn with(name: &str, filing: bool) -> Desk {
        std::env::set_var("ERGON_MAIL_SEND", "on");
        let root = std::env::temp_dir().join(format!("ergon-changes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let calls: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = calls.clone();
        let model = serve_with(move |req| {
            let v: Value = serde_json::from_str(req).unwrap_or(Value::Null);
            let (system, user) = (v["messages"][0]["content"].as_str().unwrap_or(""), v["messages"][1]["content"].as_str().unwrap_or(""));
            log.lock().unwrap().push(system.chars().take(60).collect());
            let said = |f: &dyn Fn(&str) -> String| -> Value {
                let asked: serde_json::Map<String, Value> = serde_json::from_str(user).unwrap_or_default();
                Value::Object(asked.iter().map(|(k, w)| (k.clone(), json!(f(w.as_str().unwrap_or(""))))).collect())
            };
            let content = if system.starts_with("Translate these sentences from a business email into Spanish") {
                // A faithful translation: the words change, every blank and figure stays.
                said(&|w| format!("[ES] {w}"))
            } else if system.starts_with("Translate these sentences") {
                said(&|_| "Ola.".to_string()) // loses every blank and amount: must not be used
            } else if system.starts_with("A customer is answering a price quote") {
                let answer = if user.contains("adelante") || user.contains("aprobado") {
                    "yes"
                } else if user.contains("No, gracias") || user.contains("n'acceptons pas") {
                    "no"
                } else {
                    "other"
                };
                json!({"answer": answer})
            } else if user.contains("otra escuela") {
                json!({"change_request": true, "language": "Spanish", "changes": [], "question": ""})
            } else if user.contains("al por mayor") {
                json!({"change_request": false, "language": "Spanish", "changes": [], "question": ""})
            } else if user.contains("Cambio de pedido") {
                json!({"change_request": true, "language": "Spanish", "changes": [{"sku": "CH-STK", "op": "add", "qty": 10}], "question": ""})
            } else if user.contains("recibimos todo") {
                json!({"change_request": false, "language": "Spanish", "changes": [], "question": ""})
            } else if user.contains("adicionem") {
                json!({"change_request": true, "language": "Portuguese", "changes": [{"sku": "CH-STK", "op": "add", "qty": 10}], "question": ""})
            } else if user.contains("instead of") {
                json!({"changes": [{"sku": "CH-STK", "op": "set", "qty": 150}], "question": ""})
            } else if user.contains("50%") {
                json!({"changes": [{"sku": "DK-ADJ", "op": "set", "qty": 45}], "question": ""})
            } else if user.contains("40 chairs") {
                json!({"changes": [], "question": "Do you want 40 more chairs, or 40 chairs in total?"})
            } else {
                json!({"changes": [{"sku": "NOT-A-SKU", "op": "add", "qty": 5}], "question": ""})
            };
            json!({"choices": [{"message": {"role": "assistant", "content": content.to_string()}}]}).to_string()
        });
        let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("workspace"), memory_path: root.join("data/memory.md"), model_base_url: format!("http://{model}/v1"), model_id: "mock".into(), api_key: Some("k".into()) };
        cfg.ensure_dirs().unwrap();
        let policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
        // The page picks its own port and says which, so parallel tests never race for the same free one.
        let mut portal_proc = std::process::Command::new("python3").args([concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/mock_portal.py"), "0"]).stdout(std::process::Stdio::piped()).spawn().unwrap();
        let mut port = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(portal_proc.stdout.as_mut().unwrap()), &mut port).unwrap();
        let portal: SocketAddr = format!("127.0.0.1:{}", port.trim()).parse().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let app = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let _ = serve(l, cfg);
        });
        std::thread::sleep(Duration::from_millis(80));
        let (smtp_addr, mail) = smtp_server();
        let mut seed = json!({"smtp": {"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "u", "password": "p", "from": "estimating@demo-furnishings.example"}});
        if filing {
            seed["manufacturer_url"] = json!(format!("http://{portal}"));
        }
        assert_eq!(http(app, "POST", "/api/desk/demo/seed", &seed).0, 201);
        Desk { app, portal, portal_proc, mail, calls, root, _policy: policy }
    }
    fn inbound(&self, from: &str, subject: &str, body: &str) -> Value {
        let (st, v) = http(self.app, "POST", "/api/desk/inbound", &json!({"from": from, "to": "dana@demo-furnishings.example", "subject": subject, "body": body}));
        assert_eq!(st, 201, "{v}");
        v
    }
    fn request(&self, from: &str, subject: &str, body: &str) -> Value {
        self.inbound(from, subject, body)["estimating"].clone()
    }
    /// How many times the model was asked to translate.
    fn translations(&self) -> usize {
        self.calls.lock().unwrap().iter().filter(|c| c.starts_with("Translate these sentences")).count()
    }
    fn pending(&self, kind: &str) -> Vec<Value> {
        assert_eq!(http(self.app, "POST", "/api/active-person", &json!({"id": "dana-whitfield"})).0, 200);
        http(self.app, "GET", "/api/decisions", &Value::Null).1["decisions"].as_array().unwrap().iter().filter(|d| d["status"] == "pending" && d["kind"] == kind).cloned().collect()
    }
    fn answer(&self, d: &Value, yes: bool) -> Value {
        let (st, v) = http(self.app, "POST", &format!("/api/decisions/{}/{}", d["id"].as_str().unwrap(), if yes { "approve" } else { "deny" }), &Value::Null);
        assert_eq!(st, 200, "{v}");
        v
    }
    fn filed(&self) -> Vec<Value> {
        http(self.portal, "GET", "/api/changes", &Value::Null).1["changes"].as_array().unwrap().clone()
    }
    fn contract(&self, id: &str) -> Value {
        http(self.app, "GET", "/api/desk/estimates", &Value::Null).1["contracts"][id].clone()
    }
    fn case(&self, id: &str) -> Value {
        http(self.app, "GET", "/api/desk/estimates", &Value::Null).1["cases"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = self.portal_proc.kill();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const KAREN: &str = "kdoyle@maplegrove-schools.example";

#[test]
fn one_yes_files_the_change_updates_the_quote_and_tells_the_customer() {
    let d = Desk::new("yes");
    let v = d.request(KAREN, "Change request: library order", "Hi Joe,\n\nWe need to change the chairs from 120 to 150 and add 2 more shelving units for the library.\n\nThanks,\nKaren");
    assert_eq!(v["status"], "change_held");
    // 30 chairs at $68.00 less 3% = $1,978.80, 2 shelving at $580.00, fee floor $75.00.
    assert_eq!(v["estimate"]["total_change_cents"], 197_880 + 116_000 + 7_500);
    // Nothing has left: not the manufacturer, not the customer, not the contract.
    assert!(d.filed().is_empty() && d.mail.lock().unwrap().is_empty());
    assert_eq!(d.contract("C-2026-0412")["version"], 1);
    let card = d.pending("change_packet");
    assert_eq!(card.len(), 1, "ONE card for the whole change");
    assert!(d.pending("connector_delivery").is_empty());
    let steps: Vec<&str> = card[0]["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert!(steps[0].starts_with("They wrote:") && steps[1].contains("Stackable classroom chair 120 to 150") && steps[2].contains("File the change with the manufacturer") && steps[3].contains("Reply to Karen Doyle"), "{steps:?}");

    // One yes: filed, quote updated, customer told.
    let out = d.answer(&card[0], true)["outcome"].as_str().unwrap().to_string();
    assert!(out.starts_with("Done. C-2026-0412 is now version 2") && out.contains("CHG-1001"), "{out}");
    let filed = d.filed();
    assert_eq!((filed.len(), filed[0]["order_id"].as_str().unwrap(), filed[0]["to_version"].as_i64().unwrap(), filed[0]["new_total_cents"].as_i64().unwrap()), (1, "C-2026-0412", 2, 2_108_000 + 321_380));
    let c = d.contract("C-2026-0412");
    assert_eq!((c["version"].clone(), c["status"].clone(), c["total_cents"].clone()), (json!(2), json!("verified"), json!(2_108_000 + 321_380)));
    let sent = d.mail.lock().unwrap().join("\n");
    assert!(sent.contains("To: kdoyle@maplegrove-schools.example") && sent.contains("$3,213.80") && sent.contains("$24,293.80") && sent.contains("filename=\"C-2026-0412-v2.md\""), "{sent}");
    assert!(!sent.contains("[EST-"), "a reply to the confirmation must be a new request, not an answer to a quote");
    let case = d.case("EST-0001");
    assert_eq!((case["status"].clone(), case["filing"]["id"].clone(), case["reply"]["delivery"].clone()), (json!("change_filed"), json!("CHG-1001"), json!("sent")));
    // The job's own people get their cards, as after a sign-off.
    let orders = http(d.app, "GET", "/api/desk/orders", &Value::Null).1;
    assert_eq!((orders["orders"][0]["id"].clone(), orders["orders"][0]["version"].clone()), (json!("ORD-C-2026-0412"), json!(2)));
    // The same card cannot be used twice.
    assert_eq!(http(d.app, "POST", &format!("/api/decisions/{}/approve", card[0]["id"].as_str().unwrap()), &Value::Null).0, 400);
    assert_eq!(d.filed().len(), 1);
}

#[test]
fn a_no_changes_nothing() {
    let d = Desk::new("no");
    d.request(KAREN, "Change request: chairs", "Please add 20 chairs.");
    let card = d.pending("change_packet");
    let out = d.answer(&card[0], false)["outcome"].as_str().unwrap().to_string();
    assert!(out.contains("nothing was changed, filed or sent"), "{out}");
    assert!(d.filed().is_empty() && d.mail.lock().unwrap().is_empty());
    assert_eq!((d.contract("C-2026-0412")["version"].clone(), d.case("EST-0001")["status"].clone()), (json!(1), json!("change_denied")));
}

#[test]
fn unusual_words_are_read_by_the_model_and_priced_by_exact_maths() {
    let d = Desk::new("model");
    // The parser cannot tell what "instead of" means; the model reads it, and the price is still exact.
    let v = d.request(KAREN, "Change request", "Hi, please make it 150 chairs instead of the 120 we ordered.");
    assert_eq!((v["status"].clone(), v["estimate"]["total_change_cents"].clone()), (json!("change_held"), json!(197_880 + 7_500)));
    // "by 50%" is read by the model from the order as it stands (30 desks to 45), never as 50 desks.
    let v = d.request(KAREN, "Change request", "Please increase the desks by 50%.");
    assert_eq!((v["status"].clone(), v["estimate"]["lines"][0]["to"].clone()), (json!("change_held"), json!(45)), "{v}");
    d.answer(d.pending("change_packet").last().unwrap(), false);
    // An unclear ask is one question, nothing priced, nothing held for the manufacturer.
    let v = d.request(KAREN, "Change request", "Could we get 40 chairs for the annex too?");
    assert_eq!(v["status"], "needs_review");
    assert!(v["estimate"].is_null() && v["reply"]["body"].as_str().unwrap().contains("40 more chairs, or 40 chairs in total?"), "{v}");
    assert_eq!(d.pending("change_packet").len(), 1);
    // An item the model made up prices nothing: the customer is asked instead.
    let v = d.request(KAREN, "Change request", "We would like more of the tall cabinets please.");
    assert_eq!(v["status"], "needs_review");
    assert!(d.filed().is_empty());
}

#[test]
fn a_website_form_is_matched_by_job_number_and_the_estimator_is_warned() {
    let d = Desk::new("form");
    let v = d.request("forms@website-leads.example", "Website change request", "Job: C-2026-0377\nName: Tom Reyes\nPlease add 1 more bleacher section.");
    assert_eq!(v["status"], "change_held", "{v}");
    let card = d.pending("change_packet");
    assert!(card[0]["steps"][0]["text"].as_str().unwrap().starts_with("Check first: this came from forms@website-leads.example"), "{card:?}");
    d.answer(&card[0], true);
    // The customer on the job gets the reply, not the website's address.
    let sent = d.mail.lock().unwrap().join("\n");
    assert!(sent.contains("To: treyes@westbrook-athletics.example") && !sent.contains("To: forms@"), "{sent}");
    assert_eq!(d.filed()[0]["order_id"], "C-2026-0377");
}

#[test]
fn a_manufacturer_page_that_is_down_changes_nothing_and_the_card_comes_back() {
    let mut d = Desk::new("down");
    d.request(KAREN, "Change request: chairs", "Please add 20 chairs.");
    let card = d.pending("change_packet");
    let _ = d.portal_proc.kill();
    let _ = d.portal_proc.wait();
    let out = d.answer(&card[0], true)["outcome"].as_str().unwrap().to_string();
    assert!(out.starts_with("Nothing was changed:"), "{out}");
    assert_eq!(d.contract("C-2026-0412")["version"], 1);
    assert!(d.mail.lock().unwrap().is_empty(), "the customer is not told about a change that was not filed");
    let again = d.pending("change_packet");
    assert_eq!(again.len(), 1);
    assert!(again[0]["summary"].as_str().unwrap().starts_with("Try again"), "{again:?}");
}

#[test]
fn a_card_for_an_old_version_of_the_job_is_not_carried_out() {
    let d = Desk::new("stale");
    d.request(KAREN, "Change request: chairs", "Please add 10 chairs.");
    d.request(KAREN, "Change request: desks", "Please add 5 desks.");
    let cards = d.pending("change_packet");
    assert_eq!(cards.len(), 2);
    d.answer(&cards[0], true);
    let out = d.answer(&cards[1], true)["outcome"].as_str().unwrap().to_string();
    assert!(out.starts_with("Nothing was done: job C-2026-0412 changed after this was worked out"), "{out}");
    assert_eq!((d.filed().len(), d.contract("C-2026-0412")["version"].clone()), (1, json!(2)));
}

#[test]
fn the_estimator_can_reword_the_reply_on_the_card_before_the_yes() {
    let d = Desk::new("edit");
    d.request(KAREN, "Change request: chairs", "Please add 20 chairs.");
    let card = d.pending("change_packet");
    let (st, v) = http(d.app, "POST", &format!("/api/decisions/{}/edit", card[0]["id"].as_str().unwrap()), &json!({"body": "Hi Karen,\n\nDone: 20 more chairs. Dana"}));
    assert_eq!(st, 200, "{v}");
    d.answer(&card[0], true);
    let sent = d.mail.lock().unwrap().join("\n");
    assert!(sent.contains("Done: 20 more chairs. Dana") && !sent.contains("Thanks for the change request"), "{sent}");
    assert_eq!(d.case("EST-0001")["reply"]["body"], "Hi Karen,\n\nDone: 20 more chairs. Dana");
}

#[test]
fn a_job_named_in_the_message_wins_over_the_sender_and_the_card_says_so() {
    let d = Desk::new("named");
    // Tom's own job is the bleachers, but he names the library job: the card is for that job and flags the mismatch.
    let v = d.request("treyes@westbrook-athletics.example", "Change request", "This is for job C-2026-0412: please add 6 desks.");
    assert_eq!((v["contract_id"].clone(), v["status"].clone()), (json!("C-2026-0412"), json!("change_held")), "{v}");
    let card = d.pending("change_packet");
    let first = card[0]["steps"][0]["text"].as_str().unwrap();
    assert!(first.starts_with("Check first: this came from treyes@westbrook-athletics.example, not kdoyle@maplegrove-schools.example"), "{first}");
    d.answer(&card[0], true);
    let sent = d.mail.lock().unwrap().join("\n");
    assert!(sent.contains("To: kdoyle@maplegrove-schools.example") && !sent.contains("To: treyes@"), "{sent}");
}

#[test]
fn an_older_mail_quoted_below_the_request_is_not_read_as_the_request() {
    let d = Desk::new("quoted");
    let v = d.request(KAREN, "Re: Change request: chairs", "Latest: change the chairs to 140.\n\nOn Mon, Dec 1, Karen Doyle wrote:\n> Please also add 5 desks.\n> Joe, let me know");
    // Only the chairs: 20 more at $68.00 less 3% = $1,319.20, plus the $75.00 fee. The desks were in the quoted mail.
    assert_eq!((v["status"].clone(), v["estimate"]["lines"].as_array().unwrap().len(), v["estimate"]["total_change_cents"].clone()), (json!("change_held"), 1, json!(131_920 + 7_500)), "{v}");
}

#[test]
fn saving_the_desk_setup_again_keeps_the_manufacturer_connection() {
    let d = Desk::new("setup");
    let id = |d: &Desk| http(d.app, "GET", "/api/desk/estimates", &Value::Null).1["config"]["manufacturer_connector"].clone();
    let before = id(&d);
    assert!(before.as_str().is_some_and(|c| !c.is_empty()));
    assert_eq!(http(d.app, "POST", "/api/desk/setup", &json!({"estimator": "dana-whitfield", "signature": "Dana, Estimating"})).0, 200);
    assert_eq!(id(&d), before);
    // A connection that does not exist is refused, and nothing is saved.
    assert_eq!(http(d.app, "POST", "/api/desk/setup", &json!({"estimator": "dana-whitfield", "manufacturer_connector": "nope"})).0, 400);
    assert_eq!(id(&d), before);
}

#[test]
fn a_request_in_another_language_is_read_and_answered_in_it_with_every_figure_kept() {
    let d = Desk::new("spanish");
    let v = d.request(KAREN, "Cambio de pedido", "Hola, por favor agreguen 10 sillas a nuestro pedido. Gracias, Karen");
    assert_eq!((v["status"].clone(), v["estimate"]["lines"][0]["to"].clone()), (json!("change_held"), json!(130)), "{v}");
    let card = &d.pending("change_packet")[0];
    let steps: Vec<&str> = card["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert!(steps[0].starts_with("They wrote (Spanish):") && steps[3].contains("in Spanish"), "{steps:?}");
    let body = card["payload"]["body"].as_str().unwrap();
    // Every sentence is said in Spanish, with the customer's name, the job and the money filled in by the desk.
    assert!(body.starts_with("[ES] Hi Karen,") && body.contains("[ES] Thanks for the change request on Library and classroom refresh") && body.contains("[ES] Stackable classroom chair: 120 -> 130"), "{body}");
    assert!(body.contains("[ES] Change total: $") && body.contains("[ES] New contract total: $21,814.60"), "{body}");
    // The company's own signature is not the model's to touch.
    assert!(body.ends_with("Dana Whitfield\nEstimating\n"), "{body}");
    d.answer(card, true);
    let sent = d.mail.lock().unwrap().join("\n");
    assert!(sent.contains("[ES] Hi Karen") && sent.contains("$21,814.60") && sent.contains("C-2026-0412"), "{sent}");
    assert_eq!(d.filed().len(), 1);
}

#[test]
fn only_the_first_customer_in_a_language_waits_for_the_translation() {
    let d = Desk::new("kept");
    d.request(KAREN, "Cambio de pedido", "Hola, por favor agreguen 10 sillas a nuestro pedido. Gracias, Karen");
    assert_eq!(d.translations(), 1);
    // The same wording again, for another job and another item: nothing new to say, so the model is not asked.
    let v = d.request("treyes@westbrook-athletics.example", "Cambio de pedido", "Hola, agreguen 10 sillas.");
    assert!(v["reply"]["body"].as_str().unwrap().contains("[ES] Hi Tom,"), "{v}");
    assert!(d.translations() <= 2, "only the new item's name may be asked for, not the whole mail again");
    let again = d.translations();
    d.request(KAREN, "Cambio de pedido", "Hola, por favor agreguen 10 sillas a nuestro pedido. Gracias, Karen");
    assert_eq!(d.translations(), again, "everything was kept, so no call");
    // And what was kept is in the company's data, one file per language.
    assert!(d.root.join("data/company/desk/estimating/words/spanish.json").exists());
}

#[test]
fn a_translation_that_loses_a_figure_is_not_used_and_the_card_says_so() {
    let d = Desk::new("portuguese");
    let v = d.request(KAREN, "Pedido", "Por favor adicionem 10 cadeiras ao pedido.");
    assert_eq!(v["status"], "change_held", "{v}");
    let card = &d.pending("change_packet")[0];
    let steps: Vec<&str> = card["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect();
    assert!(steps[3].contains("in English: the Portuguese version could not be checked"), "{steps:?}");
    assert!(card["payload"]["body"].as_str().unwrap().contains("Thanks for the change request"));
}

#[test]
fn a_known_customers_other_mail_is_left_alone_in_any_language() {
    let d = Desk::new("thanks");
    assert!(d.request(KAREN, "Gracias", "Gracias, recibimos todo.").is_null());
    // The model could not make sense of it either: still ordinary mail, no case, no card.
    assert!(d.request(KAREN, "Delivery", "Where is my delivery?").is_null());
    assert!(d.pending("change_packet").is_empty() && d.pending("connector_delivery").is_empty());
    assert_eq!(http(d.app, "GET", "/api/desk/estimates", &Value::Null).1["cases"].as_array().unwrap().len(), 0);
}

#[test]
fn a_sender_with_no_job_is_recognised_in_any_language_and_asked_which_job_in_it() {
    let d = Desk::new("stranger");
    let v = d.request("nuevo@otra-escuela.example", "Necesito cambiar mi pedido", "Hola, soy de otra escuela y quiero cambiar nuestro pedido de sillas.");
    assert_eq!((v["status"].clone(), v["language"].clone(), v["contract_id"].clone()), (json!("needs_review"), json!("Spanish"), json!("")), "{v}");
    let body = v["reply"]["body"].as_str().unwrap();
    assert!(body.starts_with("[ES] Hi there,") && body.contains("[ES] I could not match your email address to an open contract"), "{body}");
    // Nothing is priced or filed, and the question waits for the estimator like any draft.
    assert!(v["estimate"].is_null() && d.pending("change_packet").is_empty() && d.filed().is_empty());
    assert_eq!(d.pending("connector_delivery").len(), 1);
    // A stranger's other mail, in any language, is left alone.
    assert!(d.request("ventas@mayorista.example", "Muebles", "Les ofrecemos muebles al por mayor.").is_null());
    assert_eq!(http(d.app, "GET", "/api/desk/estimates", &Value::Null).1["cases"].as_array().unwrap().len(), 1);
}

#[test]
fn a_sender_with_no_job_who_writes_english_still_gets_the_english_question() {
    let d = Desk::new("stranger-en");
    let v = d.request("someone@new-school.example", "Change request", "We would like to change our order, please.");
    assert_eq!((v["status"].clone(), v["language"].clone()), (json!("needs_review"), json!("")), "{v}");
    assert!(v["reply"]["body"].as_str().unwrap().contains("I could not match your email address to an open contract"), "{v}");
    assert_eq!(d.translations(), 0);
}

/// A desk that only quotes, with a quote for Karen's 20 chairs sent and waiting for her answer.
fn quoted(name: &str) -> Desk {
    let d = Desk::with(name, false);
    let v = d.request(KAREN, "Change request: chairs", "Please add 20 chairs.");
    assert_eq!(v["status"], "reply_held", "{v}");
    d.answer(&d.pending("connector_delivery")[0], true);
    assert_eq!(d.case("EST-0001")["status"], "reply_sent");
    d
}

fn reply_to_quote(d: &Desk, body: &str) -> Value {
    let v = d.inbound(KAREN, "Re: Change request: chairs [EST-0001]", body);
    assert_eq!(v["kind"], "estimate_reply", "{v}");
    v["case"].clone()
}

#[test]
fn a_yes_in_any_language_amends_the_contract() {
    let d = quoted("yes-es");
    assert_eq!(reply_to_quote(&d, "Sí, adelante. Gracias.")["status"], "amended");
    assert_eq!(d.contract("C-2026-0412")["version"], 2);
}

#[test]
fn a_no_in_any_language_closes_the_case_and_changes_nothing() {
    let d = quoted("no-es");
    assert_eq!(reply_to_quote(&d, "No, gracias.")["status"], "declined");
    assert_eq!(d.contract("C-2026-0412")["version"], 1);
}

#[test]
fn a_no_that_the_english_words_would_read_as_a_yes_goes_to_the_estimator_as_a_question() {
    let d = quoted("no-fr");
    // "n'acceptons" contains the English word "accept": the model says no, the words say yes, so a person decides.
    assert_eq!(reply_to_quote(&d, "Nous n'acceptons pas ce prix.")["status"], "needs_review");
    assert_eq!(d.contract("C-2026-0412")["version"], 1);
    assert_eq!(d.pending("estimate_question").len(), 1);
}

#[test]
fn a_question_and_the_quote_quoted_below_it_are_not_a_yes() {
    let d = quoted("question");
    // The quote itself says "approved" in the part the customer's mail quotes; only what she just wrote counts.
    let body = "What about installation?\n\nOn Mon, Dec 1, Dana wrote:\n> Reply \"approved\" to this email and we will issue the amended contract.";
    assert_eq!(reply_to_quote(&d, body)["status"], "needs_review");
    assert_eq!(d.contract("C-2026-0412")["version"], 1);
}
