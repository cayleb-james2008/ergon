//! Standing duties for the office: the morning brief, chasing unpaid invoices, chasing quotes
//! that went quiet, and meeting prep. They run on their own schedule, read what Ergon already
//! holds, and speak up with one card on the Today list. Nothing is ever sent: every follow-up
//! is a draft held for a person's yes (the desk's draft connector), and what people say to each
//! draft feeds the improvement loop (`improve`), which can propose better wording.
//!
//! Chasing is done through the desk's estimator: their draft connector, their Today list.
//! State is in `company/duties.json`.

use crate::connectors::{self, InvokeOutcome};
use crate::auth::AuthStore;
use crate::desk::{self, estimating};
use crate::records::{self, now_millis};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{improve, plugin_cloud, Config, PeopleState, Person};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

pub mod promises;

const DAY_MS: u64 = 86_400_000;
/// A morning brief never pings anyone before this hour, on the server's clock.
const BRIEF_FROM_HOUR: i64 = 6;
/// Days past due when a first and a second reminder are drafted.
const INVOICE_STAGES: [u64; 2] = [7, 21];
/// Days after a quote went out when a first and a second nudge are drafted.
const QUOTE_STAGES: [u64; 2] = [3, 10];

pub const INVOICE_TARGET: &str = "prompt:invoice_followup";
pub const QUOTE_TARGET: &str = "prompt:quote_followup";
pub const INVOICE_PROMPT: &str = "Write a short, polite email body reminding a customer about an unpaid invoice. Use the details given.";
pub const QUOTE_PROMPT: &str = "Write a short, friendly email body checking whether a customer has any questions about a quote we sent. Use the details given.";

pub struct Ctx<'a> {
    pub root: &'a Config,
    pub auth: &'a AuthStore,
    pub people: &'a RwLock<PeopleState>,
}

fn path(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("duties.json")
}

pub fn state(root: &Config) -> Value {
    std::fs::read_to_string(path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn update_state(root: &Config, f: impl FnOnce(&mut Value)) {
    lock_file!(path(root));
    let mut st = state(root);
    f(&mut st);
    if let Ok(bytes) = serde_json::to_vec_pretty(&st) {
        let _ = atomic_write_bytes_with_mode(&path(root), &bytes, Some(0o600));
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn people(ctx: &Ctx) -> Vec<Person> {
    ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.clone()
}

/// Whole days between two moments.
fn days(from: u64, to: u64) -> u64 {
    to.saturating_sub(from) / DAY_MS
}

fn terms_days(terms: &str) -> u64 {
    let n: String = terms.chars().skip_while(|c| !c.is_ascii_digit()).take_while(|c| c.is_ascii_digit()).collect();
    n.parse().unwrap_or(30)
}

fn card(dir: &Path, kind: &str, title: &str, summary: &str, lines: &[String], key: &str) -> String {
    let steps: Vec<Value> = lines.iter().enumerate().map(|(i, l)| json!({"id": format!("f{i}"), "text": l, "later": false})).collect();
    records::add_decision_with(dir, kind, summary, None, "", json!({"title": title, "steps": steps, "yes": "Got it", "no": "Remind me later", "fingerprint": key}))
}

fn has_card(dir: &Path, kind: &str, key: &str) -> bool {
    records::load_decisions(dir).iter().any(|d| d["kind"] == kind && d["fingerprint"] == key)
}

// ---------------------------------------------------------------------------
// What each overdue thing looks like
// ---------------------------------------------------------------------------

struct Overdue {
    key: String,
    to: String,
    subject: String,
    facts: String,
    plain: String,
}

fn overdue_invoices(root: &Config, people: &[Person], now: u64) -> Vec<Overdue> {
    let store = records::load_clients_store(&root.data_dir);
    let mut out = Vec::new();
    for p in people {
        let dir = root.person_config(p).data_dir;
        for inv in records::load_invoices(&dir).into_iter().filter(|i| i.status == "issued") {
            let Some(issued) = inv.issued_ms else { continue };
            let late = days(issued + terms_days(&inv.payment_terms) * DAY_MS, now);
            if issued + terms_days(&inv.payment_terms) * DAY_MS > now {
                continue;
            }
            let Some(stage) = INVOICE_STAGES.iter().rposition(|d| late >= *d) else { continue };
            let to = store.clients.iter().find(|c| c.id == inv.client_id).and_then(|c| c.primary_contact().map(|k| k.email.clone())).unwrap_or_default();
            let amount = format!("${:.2}", inv.total_usd);
            out.push(Overdue {
                key: format!("inv:{}:{stage}", inv.id),
                    to,
                subject: format!("Invoice {} is {late} days past due", inv.invoice_number),
                facts: format!("{} {amount} due {} client {} days_late {late}", inv.invoice_number, records::date_string_local(issued + terms_days(&inv.payment_terms) * DAY_MS), inv.client_name),
                plain: format!("{} owes {amount} on invoice {} ({late} days late)", inv.client_name, inv.invoice_number),
            });
        }
    }
    out
}

fn quiet_quotes(root: &Config, now: u64) -> Vec<Overdue> {
    let mut out = Vec::new();
    for c in estimating::cases(root).iter().filter(|c| s(c, "status") == "reply_sent") {
        let age = days(c["ts"].as_u64().unwrap_or(now), now);
        // shortcut: age is counted from the customer's request, not from the moment the quote was approved; refine when the case records its send time
        let Some(stage) = QUOTE_STAGES.iter().rposition(|d| age >= *d) else { continue };
        out.push(Overdue {
            key: format!("quote:{}:{stage}", s(c, "id")),
            to: s(c, "from").to_string(),
            subject: format!("Checking in on your quote {}", s(c, "id")),
            facts: format!("{} {} days since the quote went out", s(c, "id"), age),
            plain: format!("{} has not answered quote {} ({age} days)", s(c, "from"), s(c, "id")),
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Drafting
// ---------------------------------------------------------------------------

/// The model's text for one prompt, or `None` when no model is set up or it fails.
pub(crate) fn model_text(cfg: &Config, system: &str, user: &str) -> Option<String> {
    if !cfg.model_configured() {
        return None;
    }
    let system = format!("{system}\n\nRespond with a JSON object: {{\"output\": \"<your answer>\"}}");
    let messages = vec![json!({"role": "system", "content": system}), json!({"role": "user", "content": user})];
    let (reply, _) = crate::call_model_with_usage(cfg, "ergon-duties", &messages).ok()?;
    reply["output"].as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
}

/// What the improvement loop uses to test a new wording: the real model when set up.
pub fn model_runner(cfg: &Config) -> impl Fn(&str, &str) -> Result<String, String> + '_ {
    move |prompt, input| model_text(cfg, prompt, input).ok_or_else(|| "no model answer".to_string())
}

fn fallback(kind: &str, o: &Overdue) -> String {
    match kind {
        "invoice" => format!("Hello,\n\nA quick reminder that {}.\n\nCould you let me know when we can expect payment? If it has already gone out, thank you, and please ignore this note.\n", o.plain),
        _ => format!("Hello,\n\nI wanted to check in on {}.\n\nDo you have any questions, or would you like to go ahead? Happy to help either way.\n", o.plain),
    }
}

fn est_cfg(ctx: &Ctx) -> Option<(Config, Value)> {
    let cfg = estimating::desk_config(ctx.root);
    (!s(&cfg, "draft_connector").is_empty()).then_some(())?;
    Some((desk::estimator_cfg(ctx.root).ok()?, cfg))
}

/// Drafts one follow-up and holds it for a yes. Returns the decision id of the held draft.
fn draft(ctx: &Ctx, est: &(Config, Value), kind: &str, o: &Overdue) -> Result<String, String> {
    let (target, default) = if kind == "invoice" { (INVOICE_TARGET, INVOICE_PROMPT) } else { (QUOTE_TARGET, QUOTE_PROMPT) };
    let (prompt, arm) = improve::value_for(ctx.root, target, s(&est.1, "estimator"), default);
    // A model answer with a blank left in it ("[Your Name]") is never held for a yes: use the plain template and note it.
    let body = match model_text(&est.0, &prompt, &o.facts) {
        Some(b) if !improve::has_placeholder(&b) => b,
        Some(_) => {
            improve::signal_in(&ctx.root.data_dir, "friction", target, s(&est.1, "estimator"));
            fallback(kind, o)
        }
        None => fallback(kind, o),
    };
    let signature = s(&est.1, "signature");
    let body = if signature.is_empty() { body } else { format!("{}\n\n{signature}", body.trim_end()) };
    let id = match connectors::invoke_connector(&est.0, s(&est.1, "draft_connector"), &json!({"to": o.to, "subject": o.subject, "body": body}), None, "")? {
        InvokeOutcome::Held { decision_id, .. } => decision_id,
        // The draft connector is set to hold. If it ever delivers, say so loudly instead of pretending it was held.
        InvokeOutcome::Delivered(_) => return Err("the follow-up connector sent instead of holding; turn on approval for it".to_string()),
    };
    improve::track_draft(ctx.root, &id, target, arm, s(&est.1, "estimator"));
    Ok(id)
}

// ---------------------------------------------------------------------------
// The brief, meeting prep, and the run loop
// ---------------------------------------------------------------------------

fn brief_lines(ctx: &Ctx, p: &Person, now: u64, admin: bool, invoices: &[Overdue], quotes: &[Overdue], set_aside: usize) -> Vec<String> {
    let dir = ctx.root.person_config(p).data_dir;
    let waiting: Vec<Value> = records::load_decisions(&dir).into_iter().filter(|d| d["status"] == "pending" && !matches!(s(d, "kind"), "daily_brief" | "meeting_prep")).collect();
    let work = records::load_work(&dir);
    let finished: Vec<&Value> = work.iter().rev().filter(|e| e["finished"].as_bool() != Some(false) && now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) <= DAY_MS).collect();
    let mut lines = Vec::new();
    if !waiting.is_empty() {
        lines.push(format!("Waiting for your yes or no: {}", waiting.len()));
        lines.extend(waiting.iter().take(3).map(|d| format!("  {}", s(d, "summary"))));
        let old = waiting.iter().filter(|d| now.saturating_sub(d["ts"].as_u64().unwrap_or(now)) >= 7 * DAY_MS).count();
        if old > 0 {
            lines.push(format!("  {old} of them have waited over a week. After two weeks with no answer they are set aside and nothing is done"));
        }
    }
    if set_aside > 0 {
        lines.push(format!("Set aside after two weeks with no answer, nothing was done: {set_aside}"));
    }
    if !finished.is_empty() {
        lines.push(format!("Finished for you since yesterday: {}", finished.len()));
        lines.extend(finished.iter().take(3).map(|e| format!("  {}", crate::truncate(s(e, "task"), 100))));
    }
    let (meetings, routine) = due_today(ctx, p, now);
    lines.extend(meetings);
    if admin && !invoices.is_empty() {
        lines.push(format!("Unpaid invoices past due: {}", invoices.len()));
        lines.extend(invoices.iter().take(3).map(|o| format!("  {}", o.plain)));
    }
    if admin && !quotes.is_empty() {
        lines.push(format!("Quotes with no answer yet: {}", quotes.len()));
        lines.extend(quotes.iter().take(3).map(|o| format!("  {}", o.plain)));
    }
    // Unread mail, jobs that run every day and the one suggestion only travel with real news: alone they
    // would put a brief on the list every single morning.
    if !lines.is_empty() {
        lines.extend(routine);
        if let Some(o) = records::load_offers(&dir).iter().find(|o| o["status"] == "pending") {
            lines.push(format!("One idea: {}", s(o, "title")));
        }
    }
    lines
}

/// What today holds: meetings, then scheduled jobs and unread mail. Read only; anything that cannot be
/// read is left out, never guessed.
fn due_today(ctx: &Ctx, p: &Person, now: u64) -> (Vec<String>, Vec<String>) {
    let mut meetings = Vec::new();
    let cfg = ctx.root.person_config(p);
    let today = records::date_string_local(now);
    let mut lines: Vec<String> = crate::routines::list_routines(&cfg.data_dir)
        .iter()
        .filter(|r| crate::scheduler::compute_routine_next_run_ms(r, now).is_some_and(|t| records::date_string_local(t) == today))
        .take(3)
        .map(|r| format!("Due today: {}", s(r, "name")))
        .collect();
    // From now to local midnight.
    let local = (now as i64 + records::local_offset_minutes(now) * 60_000).max(0) as u64;
    let end = now + DAY_MS - local % DAY_MS;
    let q = format!("/me/calendarView?startDateTime={}&endDateTime={}&$select=subject&$orderby=start/dateTime&$top=5", iso(now), iso(end));
    if let Ok(Some((page, _))) = plugin_cloud::graph_get(&cfg, &q) {
        meetings.extend(page["value"].as_array().into_iter().flatten().map(|ev| format!("Meeting today: {}", crate::truncate(s(ev, "subject"), 100))));
    }
    if let Ok(Some((inbox, _))) = plugin_cloud::graph_get(&cfg, "/me/mailFolders/inbox?$select=unreadItemCount") {
        if let Some(n) = inbox["unreadItemCount"].as_u64().filter(|n| *n > 0) {
            lines.push(format!("Unread mail: {n}"));
        }
    }
    (meetings, lines)
}

/// Facts about one contact from the desk and the invoices, for meeting prep.
pub fn contact_facts(root: &Config, people: &[Person], email: &str, now: u64) -> Vec<String> {
    let e = email.to_lowercase();
    let mut out = Vec::new();
    for c in estimating::cases(root).iter().filter(|c| s(c, "from").to_lowercase() == e) {
        out.push(format!("Quote {}: {} ({} days ago)", s(c, "id"), s(c, "status").replace('_', " "), days(c["ts"].as_u64().unwrap_or(now), now)));
    }
    if let Some(k) = estimating::contracts(root).as_object().into_iter().flat_map(|m| m.values()).find(|c| s(c, "contact_email").to_lowercase() == e) {
        out.push(format!("Contract {} for {}: {}", s(k, "id"), s(k, "customer"), s(k, "project")));
    }
    let store = records::load_clients_store(&root.data_dir);
    for cl in store.clients.iter().filter(|c| c.contacts.iter().any(|k| k.email.to_lowercase() == e)) {
        for p in people {
            for inv in records::load_invoices(&root.person_config(p).data_dir).into_iter().filter(|i| i.client_id == cl.id && i.status == "issued") {
                out.push(format!("Invoice {} for ${:.2} is unpaid", inv.invoice_number, inv.total_usd));
            }
        }
    }
    out
}

pub(crate) fn iso(ms: u64) -> String {
    let (days, secs) = ((ms / 1000 / 86_400) as i64, ms / 1000 % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs % 3600 / 60, secs % 60)
}

/// Meetings in the next 24 hours from each person's connected calendar; one prep card per meeting
/// that has an outside guest Ergon knows something about. Read only.
fn meeting_prep(ctx: &Ctx, now: u64, notify: &mut impl FnMut(&str, &str, &str)) -> usize {
    let mut n = 0;
    let q = format!("/me/calendarView?startDateTime={}&endDateTime={}&$select=id,subject,start,attendees&$orderby=start/dateTime&$top=25", iso(now), iso(now + DAY_MS));
    let everyone = people(ctx);
    let off = turned_off(ctx);
    for p in everyone.iter().filter(|p| !off.contains(&p.id)) {
        let cfg = ctx.root.person_config(p);
        let Ok(Some((page, account))) = plugin_cloud::graph_get(&cfg, &q) else { continue };
        for ev in page["value"].as_array().into_iter().flatten() {
            let key = format!("meet:{}", s(ev, "id"));
            if has_card(&cfg.data_dir, "meeting_prep", &key) {
                continue;
            }
            let mut lines = Vec::new();
            for a in ev["attendees"].as_array().into_iter().flatten() {
                let addr = s(&a["emailAddress"], "address");
                if !addr.eq_ignore_ascii_case(&account) {
                    lines.extend(contact_facts(ctx.root, &everyone, addr, now).into_iter().map(|l| format!("{addr}: {l}")));
                }
            }
            if lines.is_empty() {
                continue;
            }
            let title = format!("Before your meeting: {}", s(ev, "subject"));
            card(&cfg.data_dir, "meeting_prep", &title, &title, &lines, &key);
            notify(&p.id, &title, &lines.join(". "));
            n += 1;
        }
    }
    n
}

/// People whose account is turned off: nothing of theirs is read for them any more.
fn turned_off(ctx: &Ctx) -> Vec<String> {
    ctx.auth.list_users().into_iter().filter(|u| u.disabled).map(|u| u.person_id).collect()
}

/// The office duties. Each is a routine of its own (`company_routines.rs`), so it is paused, retimed and listed
/// like any other recurring work.
pub const DUTIES: [&str; 3] = ["follow-ups", "brief", "meeting-prep"];

/// Does one office duty now. When it runs is that routine's schedule, not a clock in here: every duty is safe to
/// repeat (a follow-up is drafted once, a card is posted once, the brief comes once a day). `notify` is told
/// about each new card so the person's phone can ping. Returns the duties that did something.
pub fn run(ctx: &Ctx, now: u64, duty: &str, mut notify: impl FnMut(&str, &str, &str)) -> Vec<&'static str> {
    let mut ran = Vec::new();
    if !ctx.auth.has_users() {
        return ran;
    }
    let everyone = people(ctx);
    match duty {
        "follow-ups" => {
            if follow_ups(ctx, now, &everyone, &mut notify) {
                ran.push("followups");
            }
        }
        "brief" => ran.extend(briefs(ctx, now, &everyone, &mut notify)),
        "meeting-prep" => ran.extend((meeting_prep(ctx, now, &mut notify) > 0).then_some("meeting_prep")),
        _ => {}
    }
    update_state(ctx.root, |st| st["last_run_ms"] = json!(now_millis()));
    ran
}

/// Follow-up drafts, each held for a yes and never repeated.
fn follow_ups(ctx: &Ctx, now: u64, everyone: &[Person], notify: &mut impl FnMut(&str, &str, &str)) -> bool {
    let Some(est) = est_cfg(ctx) else { return false };
    let invoices = overdue_invoices(ctx.root, everyone, now);
    let quotes = quiet_quotes(ctx.root, now);
    let mut made = 0;
    for (kind, items) in [("invoice", &invoices), ("quote", &quotes)] {
        for o in items.iter().filter(|o| !o.to.is_empty()) {
            if state(ctx.root)["followups"][&o.key].is_string() {
                continue;
            }
            match draft(ctx, &est, kind, o) {
                Ok(id) => {
                    update_state(ctx.root, |st| st["followups"][&o.key] = json!(id));
                    made += 1;
                    notify(s(&est.1, "estimator"), "A follow-up is ready for your yes", &o.plain);
                }
                Err(e) => update_state(ctx.root, |st| st["last_error"] = json!(e)),
            }
        }
    }
    made > 0
}

/// The brief: once a day per person, only when there is something to say.
fn briefs(ctx: &Ctx, now: u64, everyone: &[Person], notify: &mut impl FnMut(&str, &str, &str)) -> Vec<&'static str> {
    let mut ran = Vec::new();
    // Promises people made to customers in their sent mail: nudged the day before they are due, a manager told when one is missed.
    if promises::run(ctx, now, &mut *notify) > 0 {
        ran.push("promises");
    }
    let invoices = overdue_invoices(ctx.root, everyone, now);
    let quotes = quiet_quotes(ctx.root, now);
    let today = records::date_string_local(now);
    let admin_ids: Vec<String> = ctx.auth.list_users().into_iter().filter(|u| u.role.is_admin() && !u.disabled).map(|u| u.person_id).collect();
    let off = turned_off(ctx);
    for p in everyone.iter().filter(|p| !off.contains(&p.id)) {
        let dir = ctx.root.person_config(p).data_dir;
        // Counted until the next brief says so.
        let n = records::set_aside_unanswered(&dir, now) as u64;
        if n > 0 {
            update_state(ctx.root, |st| st["set_aside"][&p.id] = json!(st["set_aside"][&p.id].as_u64().unwrap_or(0) + n));
        }
        let hour = (now as i64 + records::local_offset_minutes(now) * 60_000).rem_euclid(DAY_MS as i64) / 3_600_000;
        if hour < BRIEF_FROM_HOUR || state(ctx.root)["brief"][&p.id] == json!(today) {
            continue;
        }
        let set_aside = state(ctx.root)["set_aside"][&p.id].as_u64().unwrap_or(0) as usize;
        let lines = brief_lines(ctx, p, now, admin_ids.contains(&p.id), &invoices, &quotes, set_aside);
        if lines.is_empty() {
            continue;
        }
        let title = format!("Your day, {}", p.name.split_whitespace().next().unwrap_or(&p.name));
        card(&dir, "daily_brief", &title, "What is waiting, what got done and what today holds", &lines, &format!("brief:{today}"));
        update_state(ctx.root, |st| {
            st["brief"][&p.id] = json!(today);
            st["set_aside"][&p.id] = json!(0);
        });
        notify(&p.id, &title, &lines.join(". "));
        ran.push("brief");
    }
    ran
}

/// Writes a better wording from the current one and a counts-only summary of what went wrong, following the writer's
/// instructions in force (they are improved like any other wording: `improve::writers`).
pub fn rewrite_with_model(cfg: &Config) -> impl Fn(&str, &str) -> Option<String> + '_ {
    move |current, summary| model_text(cfg, &improve::writers::instructions(cfg), &improve::writers::ask(current, summary))
}

/// The built-in wording of each prompt the duties use, by the name the improvement loop knows it by.
pub const DEFAULTS: [(&str, &str); 2] = [(INVOICE_TARGET, INVOICE_PROMPT), (QUOTE_TARGET, QUOTE_PROMPT)];

/// Every piece of wording the loop may improve, with its built-in text: the duties' prompts, then the shared
/// tools' descriptions and the subagents' instructions.
fn built_in_texts(root: &Config) -> Vec<(String, String)> {
    let shared = crate::library::Library::load(&root.data_dir).items.into_iter().filter(|i| !i.builtin).filter_map(|i| match i.kind.as_str() {
        "tool" | "skill" => Some((format!("tool:{}", i.id), i.description)),
        "subagent" => Some((format!("subagent:{}", i.id), i.instructions)),
        _ => None,
    });
    DEFAULTS.iter().map(|(a, b)| (a.to_string(), b.to_string())).chain(shared).collect()
}

/// The built-in wording of one improvable target, if it is one.
pub fn built_in(root: &Config, target: &str) -> Option<String> {
    built_in_texts(root).into_iter().find(|(t, _)| t == target).map(|(_, b)| b)
}

/// The improvement loop's housekeeping, run with the other duties: count cards left unanswered, turn
/// hotspots into proposals when an administrator has switched that on, test what is waiting, put what
/// passes on the administrators' Today lists, check rollouts and let old proposals expire.
pub fn improve_cycle(ctx: &Ctx, now: u64) {
    let root = ctx.root;
    let dirs: Vec<(String, PathBuf)> = people(ctx).iter().map(|p| (p.id.clone(), root.person_config(p).data_dir)).collect();
    improve::sweep_abandoned(root, &dirs, now);
    if !improve::paused(root) {
        if improve::auto_propose_on(root) && root.model_configured() {
            let shared = built_in_texts(root);
            let all: Vec<(&str, &str)> = shared.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            improve::propose_from_signals(root, now, &all, &rewrite_with_model(root));
            improve::writers::cycle(root, now, &all, &model_runner(root));
        }
        improve::writers::watch(root);
        let run = model_runner(root);
        let admins: Vec<PathBuf> = crate::it_duties::admin_dirs(&crate::it_duties::Ctx { root: ctx.root, auth: ctx.auth, people: ctx.people }).into_iter().map(|a| a.1).collect();
        for p in improve::list(root).iter().filter(|p| p["status"] == "proposed") {
            let id = p["id"].as_str().unwrap_or("");
            if improve::test(root, id, &run).is_ok_and(|t| t["status"] == "ready") {
                improve::auto_decide(root, id);
            }
        }
        // Whatever waits for a person gets its card, however it arrived (a card is only ever posted once).
        for p in improve::list(root).iter().filter(|p| p["status"] == "ready") {
            improve::post_cards(root, p["id"].as_str().unwrap_or(""), &admins);
        }
    }
    improve::expire_old(root, now);
    for p in improve::list(root).iter().filter(|p| p["status"] == "canary") {
        let _ = improve::advance(root, p["id"].as_str().unwrap_or(""));
    }
}
