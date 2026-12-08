//! Proof for the standing duties: the morning brief, chasing unpaid invoices and quiet quotes,
//! and meeting prep. Stand-ins only: a loopback mail server that counts connections and a fake
//! Microsoft calendar. The rule under test is that nothing is ever sent without a person's yes.

use ergon_rs::desk::{self, estimating, mail};
use ergon_rs::{duties, improve, plugin_cloud, records, secret_store, tripwire, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

const DAY: u64 = 86_400_000;

fn smtp_counter() -> (SocketAddr, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let n = Arc::new(AtomicUsize::new(0));
    let c = n.clone();
    std::thread::spawn(move || for _ in l.incoming().flatten() { c.fetch_add(1, Ordering::SeqCst); });
    (addr, n)
}

/// A calendar with one meeting tomorrow morning with the school's contact.
fn fake_calendar(attendee: &str) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let attendee = attendee.to_string();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
            }
            let body = json!({"unreadItemCount": 4, "value": [{"id": "ev-1", "subject": "Library walk-through", "attendees": [
                {"emailAddress": {"address": attendee}}, {"emailAddress": {"address": "ada@x.example"}}]}]}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
        }
    });
    addr
}

/// A model that always answers with the same text, wrapped the way the duties ask for it.
fn fixed_model(text: &str) -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let content = json!({"output": text}).to_string();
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
            let _ = std::io::Read::read_exact(&mut r, &mut body);
            let out = json!({"choices": [{"message": {"role": "assistant", "content": content}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    format!("http://{addr}/v1")
}

struct World {
    cfg: Config,
    people: RwLock<ergon_rs::PeopleState>,
    auth: ergon_rs::auth::AuthStore,
    admin_dir: std::path::PathBuf,
    dana_dir: std::path::PathBuf,
    smtp: Arc<AtomicUsize>,
    _policy: tripwire::ScopedLocalPolicy,
}

fn world(tag: &str) -> World {
    std::env::remove_var("ERGON_MAIL_SEND");
    let root = std::env::temp_dir().join(format!("ergon-duties-fu-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    let policy = tripwire::ScopedLocalPolicy::new(&cfg.data_dir, Some(true), Some(true));
    let people = RwLock::new(ergon_rs::PeopleState::load(&cfg));
    let auth = ergon_rs::auth::AuthStore::load(&cfg.data_dir);
    let admin = auth.setup_initial_admin("ada", "AdminPassword123", Some("Ada Admin"), Some("ada@x.example"), &people, &cfg).unwrap();
    let admin_dir = cfg.person_config(&people.read().unwrap().people.iter().find(|p| p.id == admin.person_id).cloned().unwrap()).data_dir;
    mail::seed_demo(&cfg).unwrap();
    let (smtp_addr, smtp) = smtp_counter();
    let est = desk::estimator_cfg_for(&cfg, "dana-whitfield").unwrap();
    estimating::seed_demo(&cfg, &est, &json!({"host": "127.0.0.1", "port": smtp_addr.port(), "security": "plain_loopback_test", "username": "demo", "password": "demo-pass", "from": "estimating@demo-furnishings.example"})).unwrap();
    World { cfg, people, auth, admin_dir, dana_dir: est.data_dir, smtp, _policy: policy }
}

fn owed_invoice(w: &World, issued_days_ago: u64) {
    let c = records::create_client(&w.cfg.data_dir, &json!({"name": "Maple Grove High", "payment_terms": "Net 30", "contacts": [{"name": "Karen Doyle", "email": "kdoyle@maplegrove-schools.example", "primary": true}]})).unwrap();
    let now = records::now_millis();
    let inv = json!({"id": "inv-1", "invoice_number": "INV-0042", "person_id": "x", "client_id": c.id, "client_name": "Maple Grove High", "engagement_id": "e1", "engagement_name": "Library", "period_label": "Nov", "currency": "USD", "payment_terms": "Net 30", "status": "issued", "line_items": [], "subtotal_usd": 4200.0, "tax_rate_pct": 0.0, "tax_amount_usd": 0.0, "total_usd": 4200.0, "notes": "", "created_ms": now, "updated_ms": now, "issued_ms": now - issued_days_ago * DAY});
    std::fs::create_dir_all(&w.admin_dir).unwrap();
    std::fs::write(records::invoices_path(&w.admin_dir), json!({"invoices": [inv]}).to_string()).unwrap();
}

fn quiet_quote(w: &World, days_ago: u64) {
    let case = json!({"id": "Q-7", "ts": records::now_millis() - days_ago * DAY, "mode": "draft", "from": "treyes@westbrook-athletics.example", "subject": "Bleachers", "request": "", "contract_id": "C-2026-0377", "status": "reply_sent"});
    let dir = desk::desk_dir(&w.cfg).join("estimating");
    std::fs::write(dir.join("cases.json"), json!([case]).to_string()).unwrap();
}

fn held(w: &World) -> Vec<Value> {
    records::load_decisions(&w.dana_dir).into_iter().filter(|d| d["kind"] == "connector_delivery").collect()
}

/// The same moments moved to late morning, so the "not before 6" rule holds whenever tests run.
fn morning(now: u64) -> u64 {
    const HOUR: u64 = 3_600_000;
    let real = records::now_millis();
    let of_day = (real as i64 + records::local_offset_minutes(real) * 60_000) as u64 % DAY;
    (now + 10 * HOUR).saturating_sub(of_day)
}

fn run(w: &World, now: u64, pings: &mut Vec<String>) -> Vec<&'static str> {
    let now = morning(now);
    let ctx = duties::Ctx { root: &w.cfg, auth: &w.auth, people: &w.people };
    duties::DUTIES.iter().flat_map(|d| duties::run(&ctx, now, d, |_, t, _| pings.push(t.to_string()))).collect()
}

#[test]
fn overdue_invoices_and_quiet_quotes_become_held_drafts_and_nothing_is_sent() {
    let w = world("held");
    owed_invoice(&w, 41); // Net 30: eleven days late
    quiet_quote(&w, 5);
    let now = records::now_millis();
    let mut pings = Vec::new();
    let ran = run(&w, now, &mut pings);
    assert!(ran.contains(&"followups") && ran.contains(&"brief"), "{ran:?}");

    let drafts = held(&w);
    assert_eq!(drafts.len(), 2, "one for the invoice, one for the quote: {drafts:?}");
    let all = drafts.iter().map(|d| d["payload_preview"].to_string() + &d["detail"].to_string()).collect::<String>();
    assert!(all.contains("kdoyle@maplegrove-schools.example") && all.contains("treyes@westbrook-athletics.example"), "{all}");
    assert!(drafts.iter().all(|d| d["status"] == "pending"));
    assert_eq!(w.smtp.load(Ordering::SeqCst), 0, "nothing may reach the mail server before a yes");

    // The brief names the unpaid invoice and the quiet quote on the admin's Today list, once.
    let brief: Vec<Value> = records::load_decisions(&w.admin_dir).into_iter().filter(|d| d["kind"] == "daily_brief").collect();
    assert_eq!(brief.len(), 1);
    let lines = brief[0]["steps"].to_string();
    assert!(lines.contains("INV-0042") && lines.contains("Q-7"), "{lines}");

    // A second pass in the same hour, or the same day, repeats nothing.
    // Later the same day; near midnight that is only a second later, so the test never crosses into tomorrow.
    let later = |hours: u64| Some(now + hours * 3_600_000).filter(|t| records::date_string_local(*t) == records::date_string_local(now)).unwrap_or(now + 1_000);
    assert!(run(&w, later(1), &mut pings).iter().all(|d| *d != "followups" && *d != "brief"));
    run(&w, later(3), &mut pings);
    assert_eq!(held(&w).len(), 2);
    assert_eq!(records::load_decisions(&w.admin_dir).iter().filter(|d| d["kind"] == "daily_brief").count(), 1);
    assert_eq!(w.smtp.load(Ordering::SeqCst), 0);
}

#[test]
fn nothing_due_means_nothing_posted() {
    let w = world("quiet");
    owed_invoice(&w, 10); // not yet due
    quiet_quote(&w, 1);
    let mut pings = Vec::new();
    assert!(run(&w, records::now_millis(), &mut pings).is_empty());
    assert!(held(&w).is_empty() && pings.is_empty());
}

#[test]
fn a_second_reminder_follows_only_after_the_first_stage_has_passed() {
    let w = world("stages");
    owed_invoice(&w, 41);
    let now = records::now_millis();
    run(&w, now, &mut Vec::new());
    assert_eq!(held(&w).len(), 1);
    // Three weeks past due: a firmer second reminder, once.
    run(&w, now + 11 * DAY, &mut Vec::new());
    run(&w, now + 12 * DAY, &mut Vec::new());
    assert_eq!(held(&w).len(), 2);
    assert_eq!(w.smtp.load(Ordering::SeqCst), 0);
}

#[test]
fn a_yes_or_no_on_a_draft_is_recorded_for_the_improvement_loop() {
    let w = world("signals");
    owed_invoice(&w, 41);
    run(&w, records::now_millis(), &mut Vec::new());
    let id = held(&w)[0]["id"].as_str().unwrap().to_string();
    improve::note_decision(&w.cfg, &id, false);
    improve::note_decision(&w.cfg, &id, false); // settling twice must not count twice
    improve::note_decision(&w.cfg, "unrelated-decision", true);
    let sig = improve::signals(&w.cfg);
    assert_eq!(sig.len(), 1, "{sig:?}");
    assert_eq!(sig[0]["kind"], "deny");
    assert_eq!(sig[0]["target"], duties::INVOICE_TARGET);
    assert_eq!(sig[0]["arm"], "built-in");
}

#[test]
fn meeting_prep_card_lists_what_ergon_knows_about_the_guest_once() {
    let w = world("meeting");
    owed_invoice(&w, 5);
    let graph = fake_calendar("kdoyle@maplegrove-schools.example");
    plugin_cloud::save_oauth_app_config(&w.cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    secret_store::set_secret(&w.admin_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(w.admin_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "ada@x.example", "scopes": "Calendars.Read", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();
    let now = records::now_millis();
    let ran = run(&w, now, &mut Vec::new());
    assert!(ran.contains(&"meeting_prep"), "{ran:?}");
    let cards: Vec<Value> = records::load_decisions(&w.admin_dir).into_iter().filter(|d| d["kind"] == "meeting_prep").collect();
    assert_eq!(cards.len(), 1);
    let lines = cards[0]["steps"].to_string();
    assert!(lines.contains("Contract C-2026-0412") && lines.contains("Maple Grove Regional High School"), "{lines}");
    assert!(lines.contains("INV-0042"), "{lines}");
    run(&w, now + 2 * 3_600_000, &mut Vec::new());
    assert_eq!(records::load_decisions(&w.admin_dir).iter().filter(|d| d["kind"] == "meeting_prep").count(), 1);
}

#[test]
fn a_model_draft_with_a_blank_left_in_it_is_replaced_and_noted_never_held() {
    let mut w = world("blank");
    w.cfg.model_base_url = fixed_model("Dear Karen,\n\nPlease pay soon.\n\nThanks,\n[Your Name]");
    w.cfg.model_id = "m".into();
    w.cfg.api_key = Some("k".into());
    owed_invoice(&w, 41);
    run(&w, records::now_millis(), &mut Vec::new());
    let drafts = held(&w);
    assert_eq!(drafts.len(), 1, "{drafts:?}");
    let body = drafts[0]["payload"]["body"].as_str().unwrap();
    assert!(!improve::has_placeholder(body) && body.contains("quick reminder"), "{body}");
    let sig = improve::signals(&w.cfg);
    assert!(sig.iter().any(|e| e["kind"] == "friction" && e["target"] == duties::INVOICE_TARGET), "{sig:?}");
    assert_eq!(w.smtp.load(Ordering::SeqCst), 0);
}

#[test]
fn changing_a_held_draft_before_the_yes_is_recorded_as_an_edit_and_is_what_gets_sent() {
    let w = world("edit");
    owed_invoice(&w, 41);
    run(&w, records::now_millis(), &mut Vec::new());
    let id = held(&w)[0]["id"].as_str().unwrap().to_string();
    // Blanks are refused; a real change is stored, with a fresh fingerprint, and leaves one edit signal without text.
    let old = records::edit_pending_draft(&w.dana_dir, &id, "Hi Karen, could you pay INV-0042 this week? Thanks, Dana").unwrap();
    improve::note_edit(&w.cfg, &id, &old, "Hi Karen, could you pay INV-0042 this week? Thanks, Dana");
    let d = held(&w).remove(0);
    assert_eq!(d["payload"]["body"], "Hi Karen, could you pay INV-0042 this week? Thanks, Dana");
    assert!(d["payload_preview"].as_str().unwrap().contains("this week"));
    let sig = improve::signals(&w.cfg);
    let e = sig.iter().find(|e| e["kind"] == "edit").expect("edit signal");
    assert_eq!(e["target"], duties::INVOICE_TARGET);
    assert!(e["edit_ratio"].as_f64().unwrap() > 0.2 && !e.to_string().contains("Karen"));
    // Once it is no longer waiting, it cannot be rewritten.
    records::resolve_decision(&desk::estimator_cfg_for(&w.cfg, "dana-whitfield").unwrap(), &id, false).unwrap();
    assert!(records::edit_pending_draft(&w.dana_dir, &id, "too late").is_err());
}

#[test]
fn placeholders_are_spotted_and_ordinary_text_is_not() {
    for bad in ["Hi [Your Name]", "Dear {{client}},", "TODO: add amount", "Regards, [Company]"] {
        assert!(improve::has_placeholder(bad), "{bad}");
    }
    for ok in ["See https://x.example/a[1] for details", "Invoice [INV-0042] is due", "Hello Karen, a reminder about INV-0042.", "Net 30 (due 12/05)"] {
        assert!(!improve::has_placeholder(ok), "{ok}");
    }
}

#[test]
fn ignored_cards_are_nudged_then_set_aside_and_security_ones_wait() {
    let w = world("ignored");
    let card = |kind: &str, days_old: u64| {
        let id = records::add_decision(&w.admin_dir, kind, &format!("{kind} {days_old}"), None, "");
        let mut all = records::load_decisions(&w.admin_dir);
        all.iter_mut().find(|d| d["id"] == id).unwrap()["ts"] = json!(records::now_millis() - days_old * DAY);
        std::fs::write(records::decisions_path(&w.admin_dir), json!({"decisions": all}).to_string()).unwrap();
        id
    };
    let week = card("tool_offer", 8);
    let old = card("tool_offer", 15);
    let alarm = card("security_notice", 30);
    run(&w, records::now_millis(), &mut Vec::new());

    let all = records::load_decisions(&w.admin_dir);
    let status = |id: &str| all.iter().find(|d| d["id"] == id).unwrap()["status"].as_str().unwrap().to_string();
    assert_eq!((status(&week), status(&old), status(&alarm)), ("pending".into(), "expired".into(), "pending".into()));
    assert!(all.iter().find(|d| d["id"] == old).unwrap()["outcome"].as_str().unwrap().contains("Nothing was done"));
    let brief = all.iter().find(|d| d["kind"] == "daily_brief").unwrap()["steps"].to_string();
    assert!(brief.contains("waited over a week") && brief.contains("nothing was done: 1"), "{brief}");
}

#[test]
fn the_brief_waits_for_morning_and_says_what_today_holds() {
    let w = world("today");
    let cfg = Config { data_dir: w.admin_dir.clone(), ..w.cfg.clone() };
    let early = morning(records::now_millis()) - 7 * 3_600_000; // 3 in the morning
    let ctx = duties::Ctx { root: &w.cfg, auth: &w.auth, people: &w.people };
    let go = |now| duties::DUTIES.iter().flat_map(|d| duties::run(&ctx, now, d, |_, _, _| {})).collect::<Vec<_>>();
    let briefs = || records::load_decisions(&w.admin_dir).into_iter().filter(|d| d["kind"] == "daily_brief").collect::<Vec<_>>();

    records::append_work(&cfg, "Tidy the delivery list", "Done.", &[], "", true);
    ergon_rs::routines::create_routine(&w.admin_dir, "Send the stock count", "Count stock", "every 1h", None).unwrap();
    // Made just before the brief, whatever time of day the test runs.
    let path = ergon_rs::routines::routines_path(&w.admin_dir);
    let mut saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    saved["routines"][0]["created_ms"] = json!(early);
    std::fs::write(&path, saved.to_string()).unwrap();
    let graph = fake_calendar("kdoyle@maplegrove-schools.example");
    plugin_cloud::save_oauth_app_config(&w.cfg.data_dir, &json!({"provider": "microsoft", "client_id": "app-1", "api_base_url": format!("http://{graph}")})).unwrap();
    secret_store::set_secret(&w.admin_dir, "plugin_oauth:microsoft:access_token", "stand-in-token").unwrap();
    std::fs::write(w.admin_dir.join("plugin_connections.json"), json!({"connections": {"microsoft": {
        "provider": "microsoft", "account_email": "ada@x.example", "scopes": "Calendars.Read", "expires_at_ms": 0, "connected_at_ms": 1,
        "access_token_ref": secret_store::vault_ref("plugin_oauth:microsoft:access_token")}}}).to_string()).unwrap();

    go(early);
    assert!(briefs().is_empty(), "nobody is pinged in the night");
    go(early + 7 * 3_600_000);
    let lines = briefs()[0]["steps"].to_string();
    for want in ["Finished for you since yesterday: 1", "Tidy the delivery list", "Due today: Send the stock count", "Meeting today: Library walk-through", "Unread mail: 4"] {
        assert!(lines.contains(want), "{want} missing: {lines}");
    }
}

#[test]
fn the_engine_drafts_the_follow_up_when_its_routine_comes_due_and_never_twice() {
    let w = world("engine");
    owed_invoice(&w, 41);
    let now = morning(records::now_millis());
    ergon_rs::company_routines::seed(&w.cfg, now);
    let go = |at: u64| ergon_rs::company_routines::run_due(&w.cfg, &w.auth, &w.people, at, |_, _, _, _| {});
    assert!(go(now).contains(&"tpl-follow-ups".to_string()));
    assert_eq!(held(&w).len(), 1, "one held draft for the one overdue invoice");
    assert!(go(now + 1_000).is_empty(), "not due again a second later");
    go(now + 3_600_000);
    assert_eq!(held(&w).len(), 1, "an hour on, the same invoice is not chased again");
    assert_eq!(w.smtp.load(Ordering::SeqCst), 0, "nothing reaches the mail server before a yes");
}
