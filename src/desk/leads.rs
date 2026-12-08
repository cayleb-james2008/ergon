//! Online leads. A lead email lands with the estimator; the agent reads it,
//! looks the customer and prices up on the separate vendor website, and leaves
//! two things for one tap each: the ticket for that website and the quote reply.
//! Nothing leaves until the estimator approves. If anything needed is missing
//! the agent drafts a question for the customer instead of guessing.

use super::{desk_dir, estimating, money, read, s, with_lock, write, Mail};
use crate::connectors::{self, InvokeOutcome};
use crate::{llm, records, tripwire, Config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn config_path(root: &Config) -> PathBuf {
    desk_dir(root).join("leads").join("config.json")
}
fn cases_path(root: &Config) -> PathBuf {
    desk_dir(root).join("leads").join("cases.json")
}

pub fn cases(root: &Config) -> Vec<Value> {
    read(&cases_path(root), json!([])).as_array().cloned().unwrap_or_default()
}

fn update_case(root: &Config, id: &str, f: impl FnOnce(&mut Value)) -> Result<Value, String> {
    with_lock(root, || {
        let mut all = cases(root);
        let c = all.iter_mut().find(|c| s(c, "id") == id).ok_or("unknown lead")?;
        f(c);
        let out = c.clone();
        write(&cases_path(root), &json!(all)).map(|_| out)
    })
}

/// Turn the lead handling on: where the vendor website lives and the connector that files tickets on it.
/// `ticket_connector` is a held-for-approval connector in the estimator's data dir.
pub fn setup(root: &Config, portal_url: &str, ticket_connector: &str) -> Result<Value, String> {
    let cfg = json!({"portal_url": portal_url.trim_end_matches('/'), "ticket_connector": ticket_connector});
    write(&config_path(root), &cfg).map(|_| cfg)
}

/// Demo setup: the ticket connector (held for approval) pointing at the stand-in vendor website.
pub fn seed_demo(root: &Config, est: &Config, portal_url: &str) -> Result<Value, String> {
    let body = json!({"name": "Vendor website tickets (held for approval)", "kind": "http_webhook", "method": "POST", "url": format!("{}/api/tickets", portal_url.trim_end_matches('/')), "require_approval": true});
    let policy = crate::load_workspace_policy(&est.data_dir);
    let (c, _) = connectors::upsert_outbound_connector(&est.data_dir, &body, &policy).map_err(|(_, e)| e)?;
    setup(root, portal_url, s(&c, "id"))
}

/// Does this mail read like an online quote request, and is lead handling on?
pub fn is_lead(root: &Config, mail: &Mail) -> bool {
    let t = format!("{} {}", mail.subject, mail.body).to_lowercase();
    !read(&config_path(root), Value::Null).is_null() && ["quote request", "request a quote", "website inquiry", "new lead"].iter().any(|k| t.contains(k))
}

fn portal_get(est: &Config, base: &str, path: &str, q: &[(&str, &str)]) -> Result<Value, String> {
    let url = format!("{base}{path}");
    tripwire::check_egress_for(&est.data_dir, &url, "connector")?;
    let mut r = ureq::get(&url).timeout(Duration::from_secs(10));
    for (k, v) in q {
        r = r.query(k, v);
    }
    r.call().map_err(|e| format!("the vendor website did not answer: {e}"))?.into_json().map_err(|e| e.to_string())
}

fn ask(est: &Config, system: &str, user: &str) -> Result<Value, String> {
    llm::call_model(est, "desk-leads", &[json!({"role": "system", "content": system}), json!({"role": "user", "content": user})])
}

const READ_PROMPT: &str = "You read an online lead email for a school and library furniture dealer. Reply with ONLY one JSON object: \
{\"is_lead\": true if a customer is asking for a quote or to buy, \"contact\": customer's full name, \"email\": customer's email address from the text or \"\", \"org\": their school or organization, \"phone\": \"\" if none, \"project\": a short title, \
\"items\": [{\"search\": \"one plain product word such as chairs, desks, shelving, bleachers, whiteboard\", \"qty\": whole number}], \"need_by\": the date or season they need it, in their words, or \"\", \"reason\": one sentence}. \
Use \"\" or [] when the email does not say. Never invent anything.";

const OPEN_PROMPT: &str = "You write the first two or three sentences of a reply from a furniture dealer's estimator to a customer. Plain and warm, no greeting or name at the start, no prices, no promises beyond the facts given. \
Reply with ONLY one JSON object: {\"opening\": the sentences}. If the facts list missing information, say you need it to finish the quote and do not mention it in the opening beyond that.";

fn first_name(full: &str) -> &str {
    full.split_whitespace().next().unwrap_or("there")
}

struct Steps(Instant, Vec<Value>);
impl Steps {
    fn mark(&mut self, what: &str) {
        self.1.push(json!({"step": what, "ms": self.0.elapsed().as_millis() as u64}));
    }
}

/// One lead arrived. Returns the saved case.
pub fn handle(root: &Config, est: &Config, mail: &Mail) -> Result<Value, String> {
    let cfg = read(&config_path(root), Value::Null);
    let desk = estimating::desk_config(root);
    let id = with_lock(root, || {
        let mut all = cases(root);
        let id = format!("LEAD-{:04}", all.len() + 1);
        all.push(json!({"id": id, "ts": records::now_millis(), "from": mail.from, "subject": mail.subject, "status": "working"}));
        write(&cases_path(root), &json!(all)).map(|_| id)
    })?;
    let mut st = Steps(Instant::now(), vec![]);
    let fail = |e: String| {
        let _ = update_case(root, &id, |c| c["status"] = json!("needs_review"));
        e
    };
    let facts = ask(est, READ_PROMPT, &format!("From: {}\nSubject: {}\n\n{}", mail.from, mail.subject, mail.body)).map_err(fail)?;
    st.mark("read the email");
    if facts["is_lead"] != true {
        return update_case(root, &id, |c| {
            c["status"] = json!("not_a_lead");
            c["facts"] = facts.clone();
            c["steps"] = json!(st.1);
        });
    }
    let email = Some(s(&facts, "email")).filter(|e| e.contains('@')).unwrap_or(&mail.from).to_string();
    let base = s(&cfg, "portal_url");
    let account = portal_get(est, base, "/api/accounts", &[("email", &email), ("org", s(&facts, "org"))]).map_err(fail)?["accounts"][0].clone();
    st.mark("looked the customer up on the vendor website");

    // Price every item from the customer's own price list; anything unclear becomes a question, never a guess.
    let mut lines = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    if account.is_null() {
        missing.push("which school or district this is for, so we can find your account".into());
    }
    if s(&facts, "need_by").is_empty() {
        missing.push("the date you need it by".into());
    }
    let items = facts["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        missing.push("which items you want and how many".into());
    }
    for it in &items {
        let (word, qty) = (s(it, "search"), it["qty"].as_i64().unwrap_or(0));
        let hits = portal_get(est, base, "/api/catalog", &[("q", word)]).map_err(fail)?["items"].as_array().cloned().unwrap_or_default();
        match (hits.as_slice(), account.is_null()) {
            ([p], false) if qty > 0 => {
                let each = p["price_cents"][s(&account, "price_list")].as_i64().ok_or("that item has no price on the customer's price list")? + p["install_cents"].as_i64().unwrap_or(0);
                lines.push(json!({"sku": s(p, "sku"), "desc": s(p, "desc"), "qty": qty, "each_cents": each, "total_cents": qty * each, "lead_days": p["lead_days"]}));
            }
            ([_], _) if qty > 0 => {}
            _ => missing.push(format!("the exact item and quantity for \"{word}\"")),
        }
    }
    st.mark("priced the items");
    let total: i64 = lines.iter().map(|l| l["total_cents"].as_i64().unwrap_or(0)).sum();
    let first = first_name(s(&facts, "contact")).to_string();
    let quoting = missing.is_empty();
    let note = ask(est, OPEN_PROMPT, &json!({"customer": first, "project": facts["project"], "items": lines, "missing": missing}).to_string());
    let opening = note.as_ref().ok().and_then(|n| n["opening"].as_str()).unwrap_or("Thanks for reaching out about your project.").to_string();
    // The template greets; a model that greets too gets its own greeting dropped.
    let opening = match opening.split_once(',') {
        Some((g, rest)) if ["hi ", "hello ", "dear ", "hey "].iter().any(|w| g.to_lowercase().starts_with(w)) && g.len() < 30 => rest.trim().to_string(),
        _ => opening,
    };
    let subject = format!("Re: {} [{id}]", mail.subject.trim_start_matches("Re: "));
    let mut body = format!("Hi {first},\n\n{opening}\n\n");
    if quoting {
        for l in &lines {
            body += &format!("  {} x {} at {} (installed): {}\n", l["qty"], s(l, "desc"), money(l["each_cents"].as_i64().unwrap_or(0)), money(l["total_cents"].as_i64().unwrap_or(0)));
        }
        body += &format!("\nQuote total: {} on your {} pricing, tax exempt. Typical lead time {} days.\n", money(total), s(&account, "price_list"), lines.iter().filter_map(|l| l["lead_days"].as_i64()).max().unwrap_or(0));
    } else {
        body += &format!("To finish your quote I need:\n{}\n", missing.iter().map(|m| format!("  - {m}")).collect::<Vec<_>>().join("\n"));
    }
    body += &format!("\n{}\n[{id}]\n", s(&desk, "signature"));
    st.mark("drafted the reply");

    let ticket = quoting.then(|| json!({
        "approval_summary": format!("File the ticket for {} ({}) on the vendor website", s(&facts, "project"), money(total)),
        "account_id": s(&account, "id"), "contact": s(&facts, "contact"), "email": email, "phone": s(&facts, "phone"), "project": s(&facts, "project"),
        "ship_to": s(&account, "ship_to"), "need_by": s(&facts, "need_by"), "lines": lines, "quote_total_cents": total,
        "source": "online lead", "notes": format!("Prepared by the estimator's agent from the customer's email. Lead {id}."),
    }));
    let ticket_held = match &ticket {
        Some(t) => Some(held(connectors::invoke_connector(est, s(&cfg, "ticket_connector"), t, None, "")?)),
        None => None,
    };
    let reply_held = held(connectors::invoke_connector(est, s(&desk, "draft_connector"), &json!({"to": email, "subject": subject, "body": body}), None, "")?);
    st.mark("ready for approval");
    update_case(root, &id, |c| {
        let ts = c["ts"].clone();
        *c = json!({"id": id, "ts": ts, "from": mail.from, "subject": mail.subject, "status": if quoting { "waiting" } else { "needs_info" },
            "facts": facts, "account": account, "lines": lines, "total_cents": total, "missing": missing, "steps": st.1,
            "ticket": ticket_held.map(|d| json!({"decision_id": d, "status": "held"})), "reply": {"decision_id": reply_held, "status": "held", "subject": subject, "body": body}});
    })
}

fn held(o: InvokeOutcome) -> String {
    match o {
        InvokeOutcome::Held { decision_id, .. } => decision_id,
        InvokeOutcome::Delivered(_) => String::new(),
    }
}

/// Bring waiting leads up to date with what the estimator decided on the phone.
pub fn refresh(root: &Config, est: &Config) {
    let decisions = records::load_decisions(&est.data_dir);
    let state = |part: &Value| if part.is_null() { "done" } else { match decisions.iter().find(|d| d["id"] == part["decision_id"]).map(|d| s(d, "status")) {
        Some("approved") => "done",
        Some("denied") | Some("rejected") => "denied",
        _ => "held",
    } };
    for c in cases(root).iter().filter(|c| matches!(s(c, "status"), "waiting" | "needs_info")) {
        let (t, r) = (state(&c["ticket"]), state(&c["reply"]));
        let status = match (t, r) {
            ("held", _) | (_, "held") => continue,
            ("denied", _) | (_, "denied") => "denied",
            _ => "done",
        };
        let _ = update_case(root, s(c, "id"), |c| {
            c["ticket"]["status"] = json!(t);
            c["reply"]["status"] = json!(r);
            c["status"] = json!(status);
        });
    }
}
