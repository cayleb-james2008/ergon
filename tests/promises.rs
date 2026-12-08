//! Proof for promises made to customers in sent mail: found in a person's Sent folder, nudged the day before they
//! are due with a note ready, a manager told only when one is missed, and nothing ever sent. Stand-ins only at the
//! outside edge: a loopback Microsoft Graph (it counts anything that is not a GET) and a scripted model.

use ergon_rs::desk;
use ergon_rs::{duties, plugin_cloud, records, secret_store, tripwire, Config, Person};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

const DAY: u64 = 86_400_000;
/// Tuesday 8 December 2026, 14:00 UTC: late enough that "today" is the 8th in every time zone the tests run in.
const NOW: u64 = 1_796_738_400_000;
const MONDAY: &str = "2026-12-07T15:00:00Z";

type Sent = Arc<Mutex<Vec<Value>>>;

/// The mail a person's Sent folder holds, oldest first. Anything but a GET is counted: it must stay zero.
fn fake_graph(sent: Sent) -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let writes = Arc::new(AtomicUsize::new(0));
    let w = writes.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            let (method, target) = { let mut p = line.split_whitespace(); (p.next().unwrap().to_string(), p.next().unwrap().replace("%20", " ").replace("%24", "$")) };
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
            }
            if method != "GET" { w.fetch_add(1, Ordering::SeqCst); }
            let since = target.split("sentDateTime ge ").nth(1).and_then(|s| s.split('&').next()).unwrap_or("").to_string();
            let mut value: Vec<Value> = sent.lock().unwrap().iter().filter(|m| m["sentDateTime"].as_str().unwrap_or("") >= since.as_str()).cloned().collect();
            value.truncate(25);
            let body = json!({"value": value}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    (addr, writes)
}

/// A model that answers each sent mail from a script keyed by its subject (nothing found when it is not listed)
/// and writes the same short note for every draft. Counts the mails it was asked to read.
fn scripted_model(script: Vec<(&'static str, Value)>) -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let reads = Arc::new(AtomicUsize::new(0));
    let n = reads.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
            }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let (system, user) = (req["messages"][0]["content"].as_str().unwrap_or(""), req["messages"][1]["content"].as_str().unwrap_or(""));
            let content = if system.starts_with("Write a short, friendly email body") {
                json!({"output": "Hi Ray,\n\nA quick note: the revised quote will be with you as promised.\n\nDana\n"})
            } else {
                n.fetch_add(1, Ordering::SeqCst);
                let subject = user.lines().find_map(|l| l.strip_prefix("Subject: ")).unwrap_or("");
                script.iter().find(|(s, _)| *s == subject).map(|(_, v)| v.clone()).unwrap_or_else(|| json!({"promises": [], "delivered": []}))
            };
            let out = json!({"choices": [{"message": {"role": "assistant", "content": content.to_string()}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    (format!("http://{addr}/v1"), reads)
}

struct World {
    cfg: Config,
    people: RwLock<ergon_rs::PeopleState>,
    auth: ergon_rs::auth::AuthStore,
    admin_dir: std::path::PathBuf,
    dana: Person,
    dana_dir: std::path::PathBuf,
    sent: Sent,
    graph_writes: Arc<AtomicUsize>,
    model_reads: Arc<AtomicUsize>,
    _policy: tripwire::ScopedLocalPolicy,
}

fn world(tag: &str, script: Vec<(&'static str, Value)>) -> World {
    let (model, model_reads) = scripted_model(script);
    build(tag, (model, "m".into(), "k".into()), model_reads)
}

/// Ada (administrator) and Dana (the one who writes to customers, signed in to her own Outlook), mail reading on.
fn build(tag: &str, (model_base_url, model_id, key): (String, String, String), model_reads: Arc<AtomicUsize>) -> World {
    std::env::remove_var("ERGON_MAIL_SEND");
    let root = std::env::temp_dir().join(format!("ergon-promises-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url, model_id, api_key: Some(key) };
    cfg.ensure_dirs().unwrap();
    let policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let people = RwLock::new(ergon_rs::PeopleState::load(&cfg));
    let auth = ergon_rs::auth::AuthStore::load(&cfg.data_dir);
    let admin = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@rhl.example"), &people, &cfg).unwrap();
    let dana_user = auth.create_user("dana", "Passw0rd-long-1", "member", Some("Dana Whitfield"), Some("dana@rhl.example"), &people, &cfg).unwrap();
    let find = |id: &str| people.read().unwrap().people.iter().find(|p| p.id == id).cloned().unwrap();
    let dana = find(&dana_user.person_id);
    let admin_dir = cfg.person_config(&find(&admin.person_id)).data_dir;
    let dana_dir = cfg.person_config(&dana).data_dir;
    let sent: Sent = Arc::default();
    let (graph, graph_writes) = fake_graph(sent.clone());
    plugin_cloud::save_oauth_app_config(&cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    secret_store::set_secret(&dana_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(dana_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "dana@rhl.example", "scopes": "Mail.Read", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();
    desk::inbox::set_enabled(&cfg, true).unwrap();
    World { cfg, people, auth, admin_dir, dana, dana_dir, sent, graph_writes, model_reads, _policy: policy }
}

/// "ray.okafor@x.example" -> "Ray Okafor".
fn name(addr: &str) -> String {
    addr.split('@').next().unwrap().split('.').map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

fn send(w: &World, id: &str, at: &str, to: &str, subject: &str, body: &str) {
    w.sent.lock().unwrap().push(json!({"id": id, "sentDateTime": at, "isDraft": false, "subject": subject,
        "toRecipients": [{"emailAddress": {"address": to, "name": name(to)}}], "ccRecipients": [],
        "uniqueBody": {"contentType": "text", "content": body}}));
}

fn promise(what: &str, words: &str, due: &str) -> Value {
    json!({"what": what, "words": words, "due": due, "replaces": null})
}

/// Runs the duties at `NOW` plus some days and hours (never earlier than an hour after the last run).
fn run(w: &World, days: u64, hours: u64, pings: &mut Vec<String>) -> Vec<&'static str> {
    let (ctx, now) = (duties::Ctx { root: &w.cfg, auth: &w.auth, people: &w.people }, NOW + days * DAY + hours * 3_600_000);
    duties::DUTIES.iter().flat_map(|d| duties::run(&ctx, now, d, |_, t, _| pings.push(t.to_string()))).collect()
}

/// The pings about promises (the morning brief pings too).
fn nudges(pings: &[String]) -> Vec<&str> {
    pings.iter().map(String::as_str).filter(|t| t.starts_with("Due ") || t.starts_with("A promise")).collect()
}

fn cards(dir: &std::path::Path) -> Vec<Value> {
    records::load_decisions(dir).into_iter().filter(|d| d["kind"] == "promise").collect()
}

fn items(w: &World) -> Vec<Value> {
    duties::state(&w.cfg)["promises"]["items"].as_array().cloned().unwrap_or_default()
}

fn quote_script() -> Vec<(&'static str, Value)> {
    vec![("Revised quote", json!({"promises": [promise("send the revised quote", "I'll send the revised quote Thursday.", "2026-12-10")], "delivered": []}))]
}

#[test]
fn a_promise_is_nudged_the_day_before_with_a_note_ready_and_nothing_is_sent() {
    let w = world("nudge", quote_script());
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "Hi Ray, thanks for the call. I'll send the revised quote Thursday. Dana");
    send(&w, "m2", "2026-12-07T16:00:00Z", "marcus@rhl.example", "Revised quote", "Marcus, I'll send the revised quote Thursday, as agreed.");
    let mut pings = Vec::new();

    // Tuesday: found and written down, but it is two days away, so nobody is bothered. The mail to a coworker was never read.
    run(&w, 0, 0, &mut pings);
    let found = items(&w);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0]["person"].as_str(), found[0]["to"].as_str(), found[0]["due"].as_str(), found[0]["dated"].as_bool()), (Some(w.dana.id.as_str()), Some("ray.okafor@lordschools.example"), Some("2026-12-10"), Some(true)));
    assert_eq!(w.model_reads.load(Ordering::SeqCst), 1, "only the mail to an outside address is read");
    assert!(cards(&w.dana_dir).is_empty() && cards(&w.admin_dir).is_empty() && nudges(&pings).is_empty());
    assert!(!json!(found).to_string().contains("thanks for the call"), "only the promise is kept, never the mail");

    // Wednesday: due tomorrow. One card on Dana's list with the note ready, and her phone is told.
    run(&w, 1, 0, &mut pings);
    let mine = cards(&w.dana_dir);
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["title"], "Due tomorrow: send the revised quote");
    assert!(mine[0]["summary"].as_str().unwrap().contains("You told Ray Okafor on Monday") && mine[0]["summary"].as_str().unwrap().contains("I'll send the revised quote Thursday."));
    assert!(mine[0]["detail"].as_str().unwrap().starts_with("Hi Ray,"), "{}", mine[0]["detail"]);
    assert_eq!(nudges(&pings), ["Due tomorrow: send the revised quote"]);
    assert!(cards(&w.admin_dir).is_empty(), "a manager hears nothing while it can still be kept");

    // The same hour and the next hours add nothing.
    run(&w, 1, 2, &mut pings);
    run(&w, 1, 4, &mut pings);
    assert_eq!((cards(&w.dana_dir).len(), nudges(&pings).len()), (1, 1));

    // Her yes closes it: Thursday passes without a word to anyone.
    records::resolve_decision(&w.cfg.person_config(&w.dana), mine[0]["id"].as_str().unwrap(), true).unwrap();
    run(&w, 3, 0, &mut pings);
    assert_eq!(items(&w)[0]["done"], "yes");
    assert!(cards(&w.admin_dir).is_empty());
    assert_eq!(w.graph_writes.load(Ordering::SeqCst), 0, "only GET requests reach Outlook");
    assert!(records::load_decisions(&w.dana_dir).iter().all(|d| d["kind"] != "connector_delivery"), "no send was ever parked or made");
}

#[test]
fn a_promise_that_slips_tells_the_managers_once_and_not_the_person() {
    let w = world("missed", quote_script());
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    let mut pings = Vec::new();
    run(&w, 1, 0, &mut pings);
    assert_eq!(cards(&w.dana_dir).len(), 1);
    // Thursday, still unanswered: nothing yet. Friday: it slipped.
    run(&w, 2, 0, &mut pings);
    assert!(cards(&w.admin_dir).is_empty());
    run(&w, 3, 0, &mut pings);
    let told = cards(&w.admin_dir);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0]["title"], "A promise to Ray Okafor may have slipped");
    assert!(told[0]["summary"].as_str().unwrap().starts_with("Dana told Ray Okafor") && told[0]["summary"].as_str().unwrap().contains("It was due Thursday 10 December"));
    assert_eq!(cards(&w.dana_dir).len(), 1, "Dana is not told again");
    run(&w, 4, 0, &mut pings);
    run(&w, 5, 0, &mut pings);
    assert_eq!(cards(&w.admin_dir).len(), 1, "once");
    assert!(pings.contains(&"A promise to Ray Okafor may have slipped".to_string()));
}

#[test]
fn a_no_on_the_card_is_an_answer_so_nothing_slips() {
    let w = world("no", quote_script());
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    run(&w, 1, 0, &mut Vec::new());
    records::resolve_decision(&w.cfg.person_config(&w.dana), cards(&w.dana_dir)[0]["id"].as_str().unwrap(), false).unwrap();
    run(&w, 3, 0, &mut Vec::new());
    assert!(cards(&w.admin_dir).is_empty());
    assert_eq!(items(&w)[0]["done"], "no");
}

#[test]
fn a_later_mail_that_delivers_it_closes_it_and_one_that_moves_the_date_replaces_it() {
    let w = world("later", vec![
        ("Revised quote", json!({"promises": [promise("send the revised quote", "I'll send the revised quote Thursday.", "2026-12-10")], "delivered": []})),
        ("Lead time", json!({"promises": [promise("call about the lead time", "I'll call you Friday about the lead time.", "2026-12-11")], "delivered": []})),
        ("Here is the revised quote", json!({"promises": [], "delivered": ["P-0001"]})),
        ("Sorry, Monday", json!({"promises": [{"what": "call about the lead time", "words": "I need until Monday.", "due": "2026-12-14", "replaces": "P-0002"}], "delivered": ["P-9999"]})),
    ]);
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    send(&w, "m2", "2026-12-07T16:00:00Z", "ray.okafor@lordschools.example", "Lead time", "I'll call you Friday about the lead time.");
    run(&w, 0, 0, &mut Vec::new());
    assert_eq!(items(&w).len(), 2);

    send(&w, "m3", "2026-12-08T13:00:00Z", "ray.okafor@lordschools.example", "Here is the revised quote", "Ray, here is the revised quote, attached as promised.");
    send(&w, "m4", "2026-12-08T13:30:00Z", "ray.okafor@lordschools.example", "Sorry, Monday", "Ray, sorry, I need until Monday to get you the lead time.");
    run(&w, 0, 2, &mut Vec::new());
    let all = items(&w);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!((all[0]["done"].as_str(), all[1]["done"].as_str(), all[2]["done"].is_null(), all[2]["due"].as_str()), (Some("mail"), Some("moved"), true, Some("2026-12-14")));
    // An id the model made up is ignored; the new Monday date is days off, so nothing is nudged on Wednesday.
    let mut pings = Vec::new();
    run(&w, 1, 0, &mut pings);
    assert!(cards(&w.dana_dir).is_empty() && nudges(&pings).is_empty(), "{pings:?}");
}

#[test]
fn nothing_is_read_until_an_administrator_turns_mail_reading_on() {
    let w = world("off", quote_script());
    desk::inbox::set_enabled(&w.cfg, false).unwrap();
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    run(&w, 1, 0, &mut Vec::new());
    assert!(items(&w).is_empty() && cards(&w.dana_dir).is_empty());
    assert_eq!(w.model_reads.load(Ordering::SeqCst), 0);
}

#[test]
fn a_promise_without_a_date_is_checked_three_days_on_and_one_already_past_is_left_alone() {
    let w = world("dates", vec![
        ("Photos", json!({"promises": [{"what": "send the site photos", "words": "I'll send the site photos over.", "due": null, "replaces": null}], "delivered": []})),
        ("Old news", json!({"promises": [promise("call back", "I'll call you Monday.", "2026-12-07")], "delivered": []})),
        ("Far off", json!({"promises": [promise("send the annual report", "Next year.", "2031-01-01")], "delivered": []})),
    ]);
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Photos", "Ray, I'll send the site photos over once I have them.");
    send(&w, "m0", "2026-12-04T15:00:00Z", "ray.okafor@lordschools.example", "Old news", "I'll call you Monday, Ray, about the walk-through.");
    send(&w, "m3", "2026-12-07T17:00:00Z", "ray.okafor@lordschools.example", "Far off", "I'll send the annual report next year, Ray.");
    run(&w, 0, 0, &mut Vec::new());
    let all = items(&w);
    // Three days after Monday is Thursday; one whose date passed before it was first seen is dropped; a date years out is not believed, so it counts as undated too.
    assert_eq!(all.iter().map(|i| (i["what"].as_str().unwrap(), i["due"].as_str().unwrap(), i["dated"].as_bool().unwrap())).collect::<Vec<_>>(),
        vec![("send the site photos", "2026-12-10", false), ("send the annual report", "2026-12-10", false)]);
    run(&w, 1, 0, &mut Vec::new());
    let card = &cards(&w.dana_dir)[0];
    assert!(card["summary"].as_str().unwrap().contains("given no date"), "{card}");
}

#[test]
fn an_unreadable_answer_is_tried_again_and_then_left_so_it_never_blocks_the_rest() {
    let w = world("garbled", vec![
        ("Garbled", json!({"oops": true})),
        ("Revised quote", json!({"promises": [promise("send the revised quote", "I'll send the revised quote Thursday.", "2026-12-10")], "delivered": []})),
    ]);
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Garbled", "Ray, I'll get you something soon, honestly.");
    send(&w, "m2", "2026-12-07T16:00:00Z", "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    run(&w, 0, 0, &mut Vec::new());
    run(&w, 0, 2, &mut Vec::new());
    assert!(items(&w).is_empty(), "the second mail waits behind the first for now");
    run(&w, 0, 4, &mut Vec::new());
    assert_eq!(items(&w).len(), 1, "after three tries the first is left and the second is read");
    assert!(duties::state(&w.cfg)["promises"]["last_error"].as_str().unwrap().contains("no list of promises"));
}

#[test]
fn what_people_promised_shows_in_the_waiting_list_for_the_person_and_the_managers() {
    let w = world("rows", quote_script());
    send(&w, "m1", MONDAY, "ray.okafor@lordschools.example", "Revised quote", "I'll send the revised quote Thursday.");
    run(&w, 0, 0, &mut Vec::new());
    let mine = duties::promises::open_rows(&w.cfg, &w.dana.id, false);
    assert_eq!(mine.len(), 1);
    assert_eq!((mine[0]["promised"].as_str(), mine[0]["due"].as_str(), mine[0]["kind"].as_str()), (Some("send the revised quote"), Some("2026-12-10"), Some("promise to a customer")));
    assert!(duties::promises::open_rows(&w.cfg, "someone-else", false).is_empty());
    assert_eq!(duties::promises::open_rows(&w.cfg, "someone-else", true).len(), 1);
}

// ---------------------------------------------------------------------------------------------------------------
// The real model. Ignored by default (it sends made-up mail to the model provider and costs a few cents):
//   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --release --test promises -- --ignored --nocapture
// Demo data only. The key is read from the file, handed to the model client, and never printed or written.
// ---------------------------------------------------------------------------------------------------------------

/// (id, customer, subject, the mail, the due date a reader should find; "" when the mail promises nothing).
/// The first 25 went out on Monday 7 December, the rest on Tuesday 8 December.
const MAILS: &[(&str, &str, &str, &str, &str)] = &[
    ("c01", "karen.doyle@maplegrove-schools.example", "Thanks for the call", "Hi Karen, thanks for the call this morning. Let me know if you have any other questions about the library shelving. Best, Dana", ""),
    ("p01", "ray.okafor@lordschools.example", "Revised quote", "Hi Ray, thanks for the changes on the gym bleachers. I'll send the revised quote on Thursday, once the manufacturer confirms the new rail pricing. Dana", "2026-12-10"),
    ("c02", "tom.reyes@westbrook-athletics.example", "Quote attached", "Tom, attached is the revised quote you asked for. The price is good through December 31. Dana", ""),
    ("p02", "priya.nair@harborschools.example", "Lead time on benches", "Hi Priya, good question on the lead time for the 8-foot benches. I'll call you tomorrow morning with the exact number. Dana", "2026-12-08"),
    ("c03", "jim.castillo@belmontlibrary.example", "PO number", "Jim, please send me the PO number when you have it so we can release the order to the shop. Thanks, Dana", ""),
    ("p03", "karen.doyle@maplegrove-schools.example", "Install schedule", "Karen, you'll have the install schedule for the library by end of day Friday. Dana", "2026-12-11"),
    ("c04", "lena.park@oakridgeacademy.example", "Pallets received", "Hi Lena, the pallets arrived this morning and everything checked out. Thank you for the quick turnaround. Dana", ""),
    ("c05", "omar.haddad@cedarridge.example", "Walk-through", "Omar, great meeting you at the walk-through today. Looking forward to working with you and your team. Dana", ""),
    ("p04", "sue.martin@northfieldgym.example", "Corrected invoice", "Hi Sue, you're right, the freight line was counted twice. I'll get the corrected invoice to you by Wednesday morning. Dana", "2026-12-09"),
    ("c06", "ana.silva@riversidelibrary.example", "Thanks for your patience", "Hi Ana, thanks for your patience while we sorted out the shipping. We'll be in touch. Dana", ""),
    ("p05", "tom.reyes@westbrook-athletics.example", "Contract", "Tom, the contract is with legal for a final read. Expect the signed contract in two days. Dana", "2026-12-09"),
    ("c07", "jim.castillo@belmontlibrary.example", "References", "Jim, if you'd like, I can send over a few references from similar library projects. Just say the word. Dana", ""),
    ("c08", "priya.nair@harborschools.example", "Holidays", "Happy holidays to you and the whole Harbor team! Dana", ""),
    ("p06", "omar.haddad@cedarridge.example", "Site walk", "Omar, I'll have Sasha call you Thursday to set up the site walk for the new wing. Dana", "2026-12-10"),
    ("c09", "sue.martin@northfieldgym.example", "Install date", "Sue, can you confirm the install date by Friday? We need to book the crew. Thanks, Dana", ""),
    ("c10", "lena.park@oakridgeacademy.example", "Drawings", "Lena, I sent the drawings over this morning; let me know if they came through. Dana", ""),
    ("p07", "ana.silva@riversidelibrary.example", "Warranty", "Ana, I'll send over the warranty paperwork by the end of the month. Dana", "2026-12-31"),
    ("c11", "ray.okafor@lordschools.example", "Finish options", "Ray, yes, the benches come in grey or navy. Either one is fine for us. Dana", ""),
    ("c12", "karen.doyle@maplegrove-schools.example", "Late reply", "Karen, sorry for the late reply, I was out on the job site this morning. Dana", ""),
    ("p08", "jim.castillo@belmontlibrary.example", "Replacement rail", "Jim, the replacement rail section is on order. We will ship it next week. Dana", "2026-12-18"),
    ("c13", "tom.reyes@westbrook-athletics.example", "Call me", "Tom, feel free to call me anytime at 555-0142. Dana", ""),
    ("p09", "lena.park@oakridgeacademy.example", "Finish question", "Lena, I'll follow up with the manufacturer about the finish and get back to you within two business days. Dana", "2026-12-09"),
    ("c14", "priya.nair@harborschools.example", "Shipped", "Priya, confirmed: your order shipped Friday via XPO. Tracking number attached. Dana", ""),
    ("p10", "karen.doyle@maplegrove-schools.example", "Final number", "Karen, I'll get you the final number a week from Friday. Dana", "2026-12-18"),
    ("c15", "ana.silva@riversidelibrary.example", "Thanks", "Thanks for the update, Ana. That works for us. Dana", ""),
    ("p11", "ray.okafor@lordschools.example", "Updated drawings", "Ray, I'll send the updated drawings by close of business tomorrow. Dana", "2026-12-09"),
    ("c16", "omar.haddad@cedarridge.example", "Holiday hours", "Omar, our hours over the holiday are 8 to 4, and we are closed on the 25th. Dana", ""),
    ("p12", "tom.reyes@westbrook-athletics.example", "Packing list", "Tom, I'll have the corrected packing list to you this afternoon. Dana", "2026-12-08"),
    ("c17", "jim.castillo@belmontlibrary.example", "Lead time", "Jim, the lead time on those units is six to eight weeks from approval. Dana", ""),
    ("c18", "lena.park@oakridgeacademy.example", "Submittal", "Lena, please see the attached submittal. Let me know by Thursday if the finish works for you. Dana", ""),
    ("p13", "priya.nair@harborschools.example", "Punch list", "Priya, I'll get the punch list to you by the 16th. Dana", "2026-12-16"),
    ("c19", "sue.martin@northfieldgym.example", "Permit", "Sue, good news, the permit was approved. Congratulations! Dana", ""),
    ("c20", "karen.doyle@maplegrove-schools.example", "Welcome", "Karen, welcome aboard. Here is our contact sheet for the library project. Dana", ""),
    ("p14", "ana.silva@riversidelibrary.example", "Delivery window", "Ana, I'll confirm the delivery window by Monday. Dana", "2026-12-14"),
    ("c21", "tom.reyes@westbrook-athletics.example", "Order updated", "Tom, understood. I've updated the order to 12 benches. Dana", ""),
    ("c22", "jim.castillo@belmontlibrary.example", "Thank you", "Thank you for your business this year, Jim. It has been a pleasure working with you. Dana", ""),
    ("p15", "omar.haddad@cedarridge.example", "Shop check", "Omar, let me check with the shop and I'll email you this week. Dana", "2026-12-11"),
    ("c23", "priya.nair@harborschools.example", "Quote expires", "Quick reminder, Priya, that the quote expires on December 31. Dana", ""),
    ("c24", "ray.okafor@lordschools.example", "Site visit", "Sounds good, Ray. See you at the site on Thursday. Dana", ""),
    ("c25", "lena.park@oakridgeacademy.example", "No problem", "No problem at all, Lena. Anytime. Dana", ""),
];

#[test]
#[ignore]
fn the_real_model_finds_planted_promises_with_the_right_dates_and_stays_quiet_on_idle_chatter() {
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let w = build("real", ("https://opencode.ai/inference/go/openai/v1".into(), "deepseek-v4.1-flash".into(), key), Arc::default());
    for (i, (id, to, subject, body, _)) in MAILS.iter().enumerate() {
        let (day, n) = if i < 25 { (7, i) } else { (8, i - 25) };
        send(&w, id, &format!("2026-12-{day:02}T{:02}:{:02}:00Z", 8 + n * 20 / 60, n * 20 % 60), to, subject, body);
    }
    let seen = |w: &World| duties::state(&w.cfg)["promises"]["mail"][w.dana.id.as_str()]["seen"].as_array().map_or(0, Vec::len);
    let started = std::time::Instant::now();
    let mut pings = Vec::new();
    for hour in 0..9 {
        run(&w, 0, hour, &mut pings);
        if seen(&w) >= MAILS.len() {
            break;
        }
    }
    let secs = started.elapsed().as_secs();
    let all = items(&w);
    let planted: Vec<_> = MAILS.iter().filter(|m| !m.4.is_empty()).collect();
    let (mut found, mut right) = (0, 0);
    for (id, _, _, _, due) in &planted {
        let mine: Vec<&Value> = all.iter().filter(|i| i["mail"] == *id).collect();
        found += usize::from(!mine.is_empty());
        let ok = mine.iter().any(|i| i["due"] == *due && i["dated"] == true);
        right += usize::from(ok);
        println!("  {} {id}: wanted {due}, got {:?}", if ok { "ok  " } else { "MISS" }, mine.iter().map(|i| (i["what"].as_str().unwrap_or(""), i["due"].as_str().unwrap_or(""), i["dated"].as_bool().unwrap_or(false))).collect::<Vec<_>>());
    }
    let chatter: Vec<_> = MAILS.iter().filter(|m| m.4.is_empty()).collect();
    let false_nags: Vec<_> = chatter.iter().filter(|m| all.iter().any(|i| i["mail"] == m.0)).collect();
    for (id, _, _, body, _) in &false_nags {
        println!("  FALSE NAG {id}: {body} -> {:?}", all.iter().filter(|i| i["mail"] == *id).map(|i| (i["what"].as_str().unwrap_or(""), i["due"].as_str().unwrap_or(""))).collect::<Vec<_>>());
    }
    println!("{} mails read in {secs}s; promises found {found}/{}; right date {right}/{}; false nags on idle chatter {}/{}; mail read {}/{}", MAILS.len(), planted.len(), planted.len(), false_nags.len(), chatter.len(), seen(&w), MAILS.len());

    // Ray gets the revised quote he was promised; Sue is told a new date for the invoice. Both are read against what was open.
    send(&w, "d01", "2026-12-08T13:30:00Z", "ray.okafor@lordschools.example", "Revised quote", "Ray, here is the revised quote as promised, attached. Let me know what you think. Dana");
    send(&w, "d02", "2026-12-08T13:45:00Z", "sue.martin@northfieldgym.example", "Corrected invoice", "Sue, sorry, I need until next Monday to get you the corrected invoice. The numbers still need a check from accounting. Dana");
    for hour in 9..12 {
        run(&w, 0, hour, &mut pings);
    }
    let after = items(&w);
    let state_of = |mail: &str| after.iter().find(|i| i["mail"] == mail).map(|i| (i["done"].clone(), i["due"].clone()));
    let new_for_sue = after.iter().find(|i| i["mail"] == "d02").map(|i| i["due"].clone());
    println!("  quote delivered: p01 is {:?}; delay: p04 is {:?}, new promise {:?}", state_of("p01"), state_of("p04"), new_for_sue);

    // Wednesday and Thursday: what is nudged, with a note that has no blank in it.
    run(&w, 1, 0, &mut pings);
    run(&w, 2, 0, &mut pings);
    let mine = cards(&w.dana_dir);
    let blanks = mine.iter().filter(|c| ergon_rs::improve::has_placeholder(c["detail"].as_str().unwrap_or(""))).count();
    println!("  {} nudges on Wednesday and Thursday, {blanks} notes with a blank left in; first note: {:?}", mine.len(), mine.first().map(|c| c["detail"].as_str().unwrap_or("")));

    assert_eq!(seen(&w), MAILS.len() + 2, "every mail was read");
    assert!(right >= 13, "at least 13 of 15 found with the right due date, got {right}");
    assert!(false_nags.len() <= 3, "no more than 3 false nags on idle chatter, got {}", false_nags.len());
    assert!(state_of("p01").is_some_and(|s| s.0 == "mail" || s.0 == "yes"), "the delivered quote closes its promise");
    assert!(state_of("p04").is_some_and(|s| s.0 == "moved") && new_for_sue.is_some_and(|d| d == "2026-12-14"), "the new date replaces the old promise");
    assert_eq!(blanks, 0);
    assert_eq!(w.graph_writes.load(Ordering::SeqCst), 0);
}
