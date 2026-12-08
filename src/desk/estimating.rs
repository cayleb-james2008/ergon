//! Automatic estimating. An email like "can we change 120 chairs to 150?" is
//! matched to the customer's contract, priced from the price book in exact
//! integer cents, and answered. The reply is either held for the estimator's
//! approval (`draft`) or sent straight away (`auto`). When the customer says
//! yes, the contract is amended, the new contract is sent, and the estimator
//! gets one approve/deny sign-off at the end. The maths is deterministic Rust;
//! anything the parser cannot read becomes a clarifying question for a human,
//! never a guessed price.

use super::{desk_dir, money, read, s, with_lock, write, Mail};
use crate::connectors::{self, InvokeOutcome};
use crate::{llm, records, Config};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Set,
    Add,
    Remove,
}

fn dir(root: &Config) -> PathBuf {
    desk_dir(root).join("estimating")
}
fn cases_path(root: &Config) -> PathBuf {
    dir(root).join("cases.json")
}
/// The company's one price book.
pub fn price_book(root: &Config) -> Value {
    read(&book_path(root), json!({}))
}
fn book_path(root: &Config) -> PathBuf {
    dir(root).join("price_book.json")
}
fn contracts_path(root: &Config) -> PathBuf {
    dir(root).join("contracts.json")
}
fn config_path(root: &Config) -> PathBuf {
    dir(root).join("config.json")
}

// ---------------------------------------------------------------------------
// Reading the email
// ---------------------------------------------------------------------------

const ADD: &[&str] = &["add", "adding", "additional", "more", "extra", "another", "increase", "plus"];
const REMOVE: &[&str] = &["remove", "removing", "drop", "cut", "fewer", "less", "reduce", "delete"];

fn tokens(clause: &str) -> Vec<String> {
    clause
        .to_lowercase()
        .split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn num(t: &str) -> Option<i64> {
    t.replace(',', "").parse::<i64>().ok().filter(|n| (0..=100_000).contains(n))
}

fn verb(toks: &[String]) -> Option<Op> {
    toks.iter().rev().find_map(|t| {
        if ADD.contains(&t.as_str()) {
            Some(Op::Add)
        } else if REMOVE.contains(&t.as_str()) {
            Some(Op::Remove)
        } else {
            None
        }
    })
}

/// Item mentions in the email as (sku, op, qty), plus the names it could not
/// attach a quantity or direction to.
pub fn parse_changes(book: &Value, text: &str) -> (Vec<(String, Op, i64)>, Vec<String>) {
    let mut aliases: Vec<(Vec<String>, usize)> = Vec::new();
    for (i, it) in book["items"].as_array().into_iter().flatten().enumerate() {
        for a in it["aliases"].as_array().into_iter().flatten().filter_map(|a| a.as_str()) {
            aliases.push((tokens(a), i));
        }
    }
    aliases.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
    let mut found: Vec<(String, Op, i64)> = vec![];
    let mut unresolved: Vec<(String, String)> = vec![];
    for clause in text.split(['.', '?', '!', ';', '\n']) {
        let toks = tokens(clause);
        // "by 50%" is not 50 units: the clause goes to the model, which works it out from the order as it stands.
        let pct = clause.contains('%') || toks.iter().any(|t| t == "percent");
        let mut used = vec![false; toks.len()];
        for (alias, item) in &aliases {
            let n = alias.len();
            if n == 0 || toks.len() < n {
                continue;
            }
            for i in 0..=toks.len() - n {
                if used[i..i + n].iter().any(|u| *u) || toks[i..i + n] != alias[..] {
                    continue;
                }
                used[i..i + n].iter_mut().for_each(|u| *u = true);
                let it = &book["items"][*item];
                let label = s(it, "name").to_string();
                let after = &toks[i + n..];
                let lo = i.saturating_sub(4);
                let back = (lo..i).rev().find(|&j| num(&toks[j]).is_some());
                let parsed = if pct {
                    None
                } else if let Some(j) = back {
                    let op = if j > 0 && toks[j - 1] == "to" {
                        Some(Op::Set)
                    } else {
                        verb(&toks[j + 1..i]).or_else(|| verb(&toks[..j]))
                    };
                    op.map(|op| (op, num(&toks[j]).unwrap()))
                } else if let Some(p) = after.iter().position(|t| t == "to") {
                    after.get(p + 1).and_then(|t| num(t)).map(|q| (Op::Set, q))
                } else if let Some(p) = after.iter().position(|t| t == "by") {
                    verb(&toks[..i]).zip(after.get(p + 1).and_then(|t| num(t)))
                } else {
                    None
                };
                match parsed {
                    Some((op, q)) if !found.iter().any(|(sku, _, _)| sku == s(it, "sku")) => {
                        found.push((s(it, "sku").to_string(), op, q))
                    }
                    _ => unresolved.push((s(it, "sku").to_string(), label)),
                }
            }
        }
    }
    let order = |sku: &str| book["items"].as_array().and_then(|a| a.iter().position(|i| s(i, "sku") == sku));
    found.sort_by_key(|(sku, _, _)| order(sku));
    // A bare mention (like a subject line) is fine when the same item is priced elsewhere in the mail.
    unresolved.retain(|(sku, _)| !found.iter().any(|(f, _, _)| f == sku));
    unresolved.dedup();
    (found, unresolved.into_iter().map(|(_, l)| l).collect())
}

// ---------------------------------------------------------------------------
// Pricing
// ---------------------------------------------------------------------------

fn bps(cents: i64, bps: i64) -> i64 {
    (cents * bps + 5000).div_euclid(10_000)
}

fn item<'a>(book: &'a Value, sku: &str) -> Option<&'a Value> {
    book["items"].as_array()?.iter().find(|i| s(i, "sku") == sku)
}

fn qty_of(contract: &Value, sku: &str) -> i64 {
    contract["lines"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|l| s(l, "sku") == sku)
        .and_then(|l| l["qty"].as_i64())
        .unwrap_or(0)
}

/// Price a set of changes against a contract. Adds pay unit + install (less the
/// volume discount once the new quantity reaches the tier); removals are
/// credited unit + install less the restocking fee on the unit price; a
/// change-order fee (percent with a floor) is added to any non-zero change.
pub fn estimate(book: &Value, contract: &Value, changes: &[(String, Op, i64)]) -> Result<Value, String> {
    let rules = &book["rules"];
    let mut lines = Vec::new();
    let mut subtotal = 0i64;
    let mut new_lines: Vec<(String, i64)> = Vec::new();
    for (sku, op, q) in changes {
        let it = item(book, sku).ok_or_else(|| format!("unknown item {sku}"))?;
        let (unit, install) = (it["unit_cents"].as_i64().unwrap_or(0), it["install_cents"].as_i64().unwrap_or(0));
        let old = qty_of(contract, sku);
        let new = match op {
            Op::Set => *q,
            Op::Add => old + q,
            Op::Remove => (old - q).max(0),
        };
        let d = new - old;
        new_lines.push((sku.clone(), new));
        if d == 0 {
            continue;
        }
        let amount = if d > 0 {
            let disc = rules["volume_discount"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|t| new >= t["min_units"].as_i64().unwrap_or(i64::MAX))
                .map(|t| t["pct_bps"].as_i64().unwrap_or(0))
                .max()
                .unwrap_or(0);
            let gross = d * (unit + install);
            gross - bps(d * unit, disc)
        } else {
            let gross = -d * (unit + install);
            -(gross - bps(-d * unit, rules["restock_bps"].as_i64().unwrap_or(0)))
        };
        subtotal += amount;
        lines.push(json!({"sku": sku, "name": s(it, "name"), "from": old, "to": new, "delta": d, "amount_cents": amount}));
    }
    if lines.is_empty() {
        return Err("those quantities already match the contract".to_string());
    }
    let fee = bps(subtotal.abs(), rules["change_fee_bps"].as_i64().unwrap_or(0))
        .max(rules["change_fee_min_cents"].as_i64().unwrap_or(0));
    let total_change = subtotal + fee;
    Ok(json!({
        "lines": lines,
        "new_lines": new_lines.iter().map(|(k, q)| json!({"sku": k, "qty": q})).collect::<Vec<_>>(),
        "subtotal_cents": subtotal,
        "fee_cents": fee,
        "total_change_cents": total_change,
        "old_total_cents": contract["total_cents"],
        "new_total_cents": contract["total_cents"].as_i64().unwrap_or(0) + total_change,
    }))
}

// ---------------------------------------------------------------------------
// Email text
// ---------------------------------------------------------------------------

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().filter(|n| !n.contains('@')).unwrap_or("there")
}

/// The words the desk writes to a customer, one English sentence at a time, so they can be said in the customer's
/// language without the model ever seeing a figure, a name or a job number: those are `{blanks}` filled in afterwards.
struct Say {
    /// English sentence -> the same sentence in the customer's language (empty: English).
    table: HashMap<String, String>,
    /// Every sentence asked for, so one pass over a body finds what needs saying in another language.
    asked: RefCell<Vec<String>>,
}

impl Say {
    fn english() -> Say {
        Say { table: HashMap::new(), asked: RefCell::default() }
    }
    /// `english` with its `{blanks}` filled in, in the customer's language when the table has it.
    fn t(&self, english: &str, blanks: &[(&str, &str)]) -> String {
        if english.trim().is_empty() {
            return english.to_string();
        }
        let mut asked = self.asked.borrow_mut();
        if !asked.iter().any(|a| a == english) {
            asked.push(english.to_string());
        }
        blanks.iter().fold(self.table.get(english).map_or(english, String::as_str).to_string(), |out, (k, v)| out.replace(&format!("{{{k}}}"), v))
    }
}

fn hello(say: &Say, who: &str) -> String {
    match first_name(who) {
        "there" => say.t("Hi there,", &[]),
        name => say.t("Hi {name},", &[("name", name)]),
    }
}

/// One line per priced change, then the change-order fee.
fn change_lines(est: &Value, say: &Say) -> String {
    let mut b = String::new();
    for l in est["lines"].as_array().into_iter().flatten() {
        b += &format!("  {}: {} -> {} ({:+}): {}\n", say.t(s(l, "name"), &[]), l["from"], l["to"], l["delta"].as_i64().unwrap_or(0), money(l["amount_cents"].as_i64().unwrap_or(0)));
    }
    let fee = est["fee_cents"].as_i64().unwrap_or(0);
    if fee != 0 {
        b += &format!("  {}: {}\n", say.t("Change-order handling fee", &[]), money(fee));
    }
    b
}

fn quote_body(cfg: &Value, contract: &Value, est: &Value, case_id: &str, say: &Say) -> String {
    let about = [s(contract, "project"), s(contract, "customer")].into_iter().find(|x| !x.is_empty()).unwrap_or("your order");
    let total = |label: &str, key: &str| say.t(label, &[("amount", &money(est[key].as_i64().unwrap_or(0)))]);
    let mut b = format!("{}\n\n{}\n\n", hello(say, s(contract, "contact")), say.t("Thanks for the change request on {about}. Here is the price of the change against contract {id}:", &[("about", about), ("id", s(contract, "id"))]));
    b += &change_lines(est, say);
    b += &format!(
        "\n{}\n{}\n{}\n\n{}\n\n{}\n[{case_id}]\n",
        total("Change total: {amount}", "total_change_cents"),
        total("Contract total today: {amount}", "old_total_cents"),
        total("Contract total if you approve: {amount}", "new_total_cents"),
        say.t("Reply \"approved\" to this email and we will issue the amended contract right away. Lead times stay as quoted unless we tell you otherwise.", &[]),
        s(cfg, "signature"),
    );
    b
}

fn clarify_body(cfg: &Value, who: &str, unresolved: &[String], known_contract: bool, case_id: &str, ask: &str, say: &Say) -> String {
    let rest = if !known_contract {
        say.t("I could not match your email address to an open contract. Could you send the contract number or project name?", &[])
    } else if !ask.is_empty() {
        ask.to_string() // the model wrote it in the customer's language already
    } else if unresolved.is_empty() {
        say.t("I could not find a specific item and quantity in your note. Which items would you like changed, and to what quantities?", &[])
    } else {
        say.t("To price this exactly I need the new quantity (or how many to add or remove) for: {items}.", &[("items", &unresolved.join(", "))])
    };
    format!("{}\n\n{} {rest}\n\n{}\n[{case_id}]\n", hello(say, who), say.t("Thanks for reaching out.", &[]), s(cfg, "signature"))
}

fn contract_doc(contract: &Value, book: &Value) -> String {
    let mut d = format!("# Contract {} - version {}\n\nCustomer: {}\nProject: {}\nStatus: {}\n\n| Item | Qty | Each (incl. install) | Line total |\n|---|---|---|---|\n", s(contract, "id"), contract["version"], s(contract, "customer"), s(contract, "project"), s(contract, "status"));
    let mut sum = 0;
    for l in contract["lines"].as_array().into_iter().flatten() {
        let it = item(book, s(l, "sku"));
        let each = it.map(|i| i["unit_cents"].as_i64().unwrap_or(0) + i["install_cents"].as_i64().unwrap_or(0)).unwrap_or(0);
        let q = l["qty"].as_i64().unwrap_or(0);
        sum += q * each;
        d += &format!("| {} | {} | {} | {} |\n", it.map(|i| s(i, "name")).unwrap_or(s(l, "sku")), q, money(each), money(q * each));
    }
    d += &format!("\nList-price items: {}\nAdjustments, fees and discounts: {}\n**Contract total: {}**\n\n## Amendment history\n", money(sum), money(contract["total_cents"].as_i64().unwrap_or(0) - sum), money(contract["total_cents"].as_i64().unwrap_or(0)));
    for h in contract["history"].as_array().into_iter().flatten() {
        d += &format!("- v{}: {} ({})\n", h["version"], s(h, "note"), money(h["delta_cents"].as_i64().unwrap_or(0)));
    }
    d + "\nEstimator verification: see sign-off record.\n"
}

// ---------------------------------------------------------------------------
// Cases
// ---------------------------------------------------------------------------

fn load_cases(root: &Config) -> Vec<Value> {
    read(&cases_path(root), json!([])).as_array().cloned().unwrap_or_default()
}

fn save_cases(root: &Config, cases: &[Value]) -> Result<(), String> {
    write(&cases_path(root), &json!(cases))
}

/// Wipes the customer's email text saved on cases older than `cutoff_ms`; the case, its prices and status stay.
pub fn expire_requests(root: &Config, cutoff_ms: u64, dry: bool) -> usize {
    with_lock(root, || {
        let mut cases = load_cases(root);
        let mut n = 0;
        for c in cases.iter_mut().filter(|c| c["ts"].as_u64().is_some_and(|t| t > 0 && t < cutoff_ms) && !s(c, "request").is_empty()) {
            c["request"] = json!("");
            n += 1;
        }
        if n > 0 && !dry && save_cases(root, &cases).is_err() {
            return 0;
        }
        n
    })
}

fn update_case(root: &Config, id: &str, f: impl FnOnce(&mut Value)) -> Result<Value, String> {
    with_lock(root, || {
        let mut cases = load_cases(root);
        let c = cases.iter_mut().find(|c| s(c, "id") == id).ok_or("unknown case")?;
        f(c);
        let out = c.clone();
        save_cases(root, &cases)?;
        Ok(out)
    })
}

/// A contract and the price book it was priced from, for hand-off to ordering.
pub(crate) fn contract_with_book(root: &Config, cid: &str) -> Option<(Value, Value)> {
    let c = read(&contracts_path(root), json!({}))[cid].clone();
    (!c.is_null()).then(|| (c, read(&book_path(root), json!({}))))
}

fn config(root: &Config) -> Result<Value, String> {
    let c = read(&config_path(root), Value::Null);
    if c.is_null() {
        Err("estimating is not set up yet (an admin sets it up on the Office desk page)".to_string())
    } else {
        Ok(c)
    }
}

/// What the follow-up duties read: the desk's settings, cases and contracts.
pub fn desk_config(root: &Config) -> Value {
    config(root).unwrap_or(Value::Null)
}
pub fn cases(root: &Config) -> Vec<Value> {
    load_cases(root)
}
pub fn contracts(root: &Config) -> Value {
    read(&contracts_path(root), json!({}))
}

fn send(est_cfg: &Config, connector: &str, payload: Value, attachment: Option<&str>) -> Result<(String, Option<String>), String> {
    // No sending mailbox yet: the reply is drafted for a person to send from their own mail.
    if connector.is_empty() {
        return Ok(("not_connected".to_string(), None));
    }
    match connectors::invoke_connector(est_cfg, connector, &payload, attachment, "")? {
        InvokeOutcome::Delivered(_) => Ok(("sent".to_string(), None)),
        InvokeOutcome::Held { decision_id, .. } => Ok(("held".to_string(), Some(decision_id))),
    }
}

fn new_case(root: &Config, mode: &str, mail: &Mail, contract_id: &str) -> Value {
    with_lock(root, || {
        let mut cases = load_cases(root);
        let id = format!("EST-{:04}", cases.len() + 1);
        let c = json!({"id": id, "ts": records::now_millis(), "mode": mode, "from": mail.from, "subject": mail.subject, "request": mail.body, "contract_id": contract_id, "status": "new"});
        cases.push(c.clone());
        let _ = save_cases(root, &cases);
        c
    })
}

/// The job an email is about. When `by_message` (the company files changes with a manufacturer, so a website form may
/// write from its own address) a job number in the text wins, then the sender's own job, then the customer's email in
/// the text; the card says so whenever the sender is not the job's contact.
fn find_contract(root: &Config, mail: &Mail, by_message: bool) -> Option<Value> {
    let all = read(&contracts_path(root), json!({}));
    let jobs: Vec<&Value> = all.as_object()?.values().collect();
    let (from, text) = (mail.from.to_lowercase(), format!("{} {}", mail.subject, mail.body).to_lowercase());
    let says = |c: &&&Value, key: &str| by_message && !s(c, key).is_empty() && text.contains(&s(c, key).to_lowercase());
    jobs.iter().find(|c| says(c, "id")).or_else(|| jobs.iter().find(|c| s(c, "contact_email").to_lowercase() == from)).or_else(|| jobs.iter().find(|c| says(c, "contact_email"))).map(|c| (*c).clone())
}

/// What the customer just wrote: the mail up to where the earlier mail it quotes begins, so old numbers are never read as the request.
fn fresh_text(body: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for line in body.lines() {
        let t = line.trim();
        if t.starts_with('>') || t.starts_with("-----Original Message") || t.starts_with("________") || (t.starts_with("On ") && t.ends_with("wrote:")) || (t.starts_with("From:") && !out.is_empty()) {
            break;
        }
        out.push(line);
    }
    out.join("\n")
}

/// Does the mail call itself a change request (so it reaches estimating even when no item word is in it)?
pub fn says_change(mail: &Mail) -> bool {
    let t = format!("{} {}", mail.subject, mail.body).to_lowercase();
    ["change request", "change order", "order change"].iter().any(|k| t.contains(k))
}

const READ_PROMPT: &str = "You read a customer's email about an order with a school and library furniture dealer. The email can be in any language. \
Reply with ONLY one JSON object: {\"change_request\": true if the email asks to change an order and false if it is about anything else (thanks, a question about delivery or an invoice), \"language\": \"the language of the email, in English, such as Spanish\", \"changes\": [{\"sku\": a sku from the list, \"op\": \"set\" if they say what the new total should be, \"add\" if they want that many more, \"remove\" if they want that many fewer, \"qty\": whole number}], \"question\": \"\"}. \
When we do not know their order, still say whether they ask to change one, and leave changes empty. \
For words like double, half or a percentage, work out the new total from the order as it stands now and use set; if that is not a whole number, ask instead. \
If you cannot tell which item or how many, or the email asks for nothing about these items, put ONE short plain question for the customer in question, written in the language of the email. Never invent an item or a quantity.";

/// What the model made of an email.
struct Read {
    is_change: bool,
    /// The customer's language in plain letters, or empty for English.
    language: String,
    changes: Vec<(String, Op, i64)>,
    question: String,
}

/// A language name the model gave, kept only if it is plain letters (it is shown on a card): empty for English.
fn clean_language(raw: &str) -> String {
    let l: String = raw.trim().chars().filter(|c| c.is_alphabetic() || *c == ' ' || *c == '-').take(30).collect();
    let l = l.trim().to_string();
    if ["", "english", "en"].contains(&l.to_lowercase().as_str()) { String::new() } else { l }
}

/// What the model makes of an email the parser could not read all of: whether it is a change request at all, its
/// language, the changes and, if it could not tell, one question. It only reads: every price comes from `estimate`,
/// and an unknown item, a bad number or any doubt means nothing is priced. With no `contract` (a sender we have no job
/// for) nothing can be priced, so only the first two answers are used, and "change request" must be said outright.
fn read_with_model(est_cfg: &Config, book: &Value, contract: Option<&Value>, mail: &Mail) -> Option<Read> {
    let list = |rows: &Value, f: &dyn Fn(&Value) -> String| rows.as_array().into_iter().flatten().map(f).collect::<Vec<_>>().join("\n");
    let order = contract.map_or("(we do not know which order this is)".to_string(), |c| list(&c["lines"], &|l| format!("{} x {}", s(l, "sku"), l["qty"])));
    let user = format!(
        "Items we sell:\n{}\n\nTheir order now:\n{order}\n\nEmail:\nSubject: {}\n\n{}",
        list(&book["items"], &|i| format!("{}: {}", s(i, "sku"), s(i, "name"))),
        mail.subject,
        mail.body
    );
    let v = llm::call_model(est_cfg, "desk-changes", &[json!({"role": "system", "content": READ_PROMPT}), json!({"role": "user", "content": user})]).ok()?;
    let mut out: Vec<(String, Op, i64)> = Vec::new();
    for c in v["changes"].as_array().into_iter().flatten().filter(|_| contract.is_some()) {
        let op = match s(c, "op") {
            "set" => Op::Set,
            "add" => Op::Add,
            "remove" => Op::Remove,
            _ => return None,
        };
        let qty = c["qty"].as_i64().or_else(|| c["qty"].as_str()?.trim().parse().ok()).filter(|n| (0..=100_000).contains(n))?;
        item(book, s(c, "sku"))?;
        if !out.iter().any(|(k, _, _)| k == s(c, "sku")) {
            out.push((s(c, "sku").to_string(), op, qty));
        }
    }
    let is_change = if contract.is_some() { v["change_request"] != json!(false) } else { v["change_request"] == json!(true) };
    Some(Read { is_change, language: clean_language(s(&v, "language")), changes: out, question: s(&v, "question").trim().to_string() })
}

/// Every number, amount, address and code in `text`: the words around them may change in a translation, these may not.
fn figures(text: &str) -> Vec<String> {
    let strip = |t: &str| t.trim_matches(|c: char| matches!(c, '[' | ']' | '(' | ')' | ',' | '.' | ':' | ';' | '"' | '\'' | '*')).to_string();
    text.split_whitespace().map(strip).filter(|t| t.chars().any(|c| c.is_ascii_digit()) || t.contains('@') || t.contains("://")).collect()
}

/// The `{blanks}` in a sentence, sorted: a translation must have exactly the same ones.
fn blanks(text: &str) -> Vec<String> {
    let mut b: Vec<String> = text.split('{').skip(1).filter_map(|r| r.split_once('}').map(|(k, _)| k.to_string())).collect();
    b.sort();
    b
}

/// The sentences in `asked` said in `language`: what was kept for that language, and one call to the model for the
/// rest. The model only translates sentences with blanks in them, so no figure, name or job number ever goes through
/// it, and a translation that loses a blank, a number or an address is thrown away. Kept per language (company data),
/// so only the first customer in a language waits for it. `None` if any sentence could not be said safely.
fn words(root: &Config, est_cfg: &Config, language: &str, asked: &[String]) -> Option<HashMap<String, String>> {
    let name = slug(language);
    let file = desk_dir(root).join("estimating").join("words").join(format!("{name}.json"));
    let mut kept: HashMap<String, String> = read(&file, json!({})).as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect();
    let missing: Vec<&String> = asked.iter().filter(|a| !kept.contains_key(*a)).collect();
    if !name.is_empty() && !missing.is_empty() {
        let system = format!(
            "Translate these sentences from a business email into {language}. A word in curly braces, like {{name}}, is a blank: keep it exactly as written. Keep every number, email address and code exactly as written. Add nothing and leave nothing out. The input is one JSON object; reply with ONLY one JSON object with the same keys and the translated sentences."
        );
        let user = Value::Object(missing.iter().enumerate().map(|(i, m)| (i.to_string(), json!(m))).collect()).to_string();
        if let Ok(v) = llm::call_model(est_cfg, "desk-translate", &[json!({"role": "system", "content": system}), json!({"role": "user", "content": user})]) {
            let got: Vec<(String, String)> = missing
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    let t = v[i.to_string().as_str()].as_str()?.trim().to_string();
                    (!t.is_empty() && blanks(m) == blanks(&t) && figures(m).iter().all(|f| t.contains(f.as_str()))).then(|| ((*m).clone(), t))
                })
                .collect();
            // Every sentence handed back as it came is no translation at all.
            if !(got.len() > 1 && got.iter().all(|(e, t)| e == t)) {
                with_lock(root, || {
                    let mut all = read(&file, json!({}));
                    if !all.is_object() {
                        all = json!({});
                    }
                    for (e, t) in &got {
                        all[e.as_str()] = json!(t);
                    }
                    let _ = std::fs::create_dir_all(file.parent().unwrap_or(&file));
                    let _ = write(&file, &all);
                });
                kept.extend(got);
            }
        }
    }
    asked.iter().map(|a| kept.get(a).map(|t| (a.clone(), t.clone()))).collect()
}

/// The mail in the customer's own language: built once to see which sentences it needs, said in their language, built
/// again. `false` when the language was not safely available, so the English stays and the card says so. Nothing sends
/// without the estimator's yes.
fn said(root: &Config, est_cfg: &Config, language: &str, build: impl Fn(&Say) -> String) -> (String, bool) {
    let english = Say::english();
    let body = build(&english);
    if language.is_empty() {
        return (body, false);
    }
    let asked = english.asked.take();
    match words(root, est_cfg, language, &asked) {
        Some(table) => (build(&Say { table, asked: RefCell::default() }), true),
        None => (body, false),
    }
}

/// A customer wrote asking for a change. `mode` is `"draft"` (reply held for
/// the estimator) or `"auto"` (reply sent now). Never auto-sends a price it
/// could not fully derive: unclear requests become a held clarifying draft.
/// Returns `Value::Null` for mail that turns out not to be a change request.
pub fn handle_request(root: &Config, est_cfg: &Config, mode: &str, original: &Mail) -> Result<Value, String> {
    let cfg = config(root)?;
    let book = read(&book_path(root), Value::Null);
    let filing = !s(&cfg, "manufacturer_connector").is_empty();
    let contract = find_contract(root, original, filing);
    let mail = &Mail { body: fresh_text(&original.body), ..original.clone() };
    let (mut changes, mut unresolved) = parse_changes(&book, &format!("{} . {}", mail.subject, mail.body));
    // English wording the parser, or the words "change request", already point at; anything else is the model's call.
    let plain = !changes.is_empty() || !unresolved.is_empty() || says_change(mail);
    let (mut ask, mut language) = (String::new(), String::new());
    // The model reads what the parser could not, from a customer with a job and from a sender we know nothing about.
    let model_reads = if contract.is_some() { changes.is_empty() || !unresolved.is_empty() } else { changes.is_empty() };
    if model_reads {
        match read_with_model(est_cfg, &book, contract.as_ref(), mail) {
            Some(read) if read.is_change || plain => (changes, unresolved, ask, language) = (read.changes, vec![], read.question, read.language),
            // A thanks or a question about a delivery is not ours to answer: it stays ordinary mail.
            _ if !plain => return Ok(Value::Null),
            _ => {}
        }
    }
    let case = new_case(root, mode, original, contract.as_ref().map(|c| s(c, "id")).unwrap_or(""));
    let id = s(&case, "id").to_string();
    let priced = match (&contract, changes.is_empty() || !unresolved.is_empty() || !ask.is_empty()) {
        (Some(c), false) => estimate(&book, c, &changes).map(|e| (c, e)).ok(),
        _ => None,
    };
    let to = contract.as_ref().map(|c| s(c, "contact_email")).filter(|e| !e.is_empty()).unwrap_or(&mail.from).to_string();
    // A company that files changes with the manufacturer gets ONE card for the whole change, held even in auto mode.
    if let (Some((c, e)), true) = (&priced, filing) {
        return hold_change(root, est_cfg, &cfg, &id, mail, c, e, &language);
    }
    let subject = format!("Re: {} [{id}]", mail.subject.trim_start_matches("Re: "));
    let (connector, est) = match &priced {
        Some((_, e)) => (s(&cfg, if mode == "auto" { "auto_connector" } else { "draft_connector" }), Some(e.clone())),
        None => (s(&cfg, "draft_connector"), None),
    };
    let (body, translated) = said(root, est_cfg, &language, |say| match &priced {
        Some((c, e)) => quote_body(&cfg, c, e, &id, say),
        None => clarify_body(&cfg, &mail.from, &unresolved, contract.is_some(), &id, &ask, say),
    });
    let (state, decision) = send(est_cfg, connector, json!({"to": to, "subject": subject, "body": body}), None)?;
    let status = match (&est, state.as_str()) {
        (None, _) => "needs_review",
        (_, "sent") => "reply_sent",
        (_, "not_connected") => "reply_ready",
        _ => "reply_held",
    };
    update_case(root, &id, |c| {
        c["status"] = json!(status);
        c["estimate"] = est.clone().unwrap_or(Value::Null);
        c["language"] = json!(language);
        c["reply"] = json!({"subject": subject, "body": body, "decision_id": decision, "delivery": state, "language": if translated { language.as_str() } else { "" }});
        c["unresolved"] = json!(unresolved);
    })
}

fn is_yes(text: &str) -> Option<bool> {
    let t = text.to_lowercase();
    let no = ["decline", "no thanks", "hold off", "do not proceed", "don't proceed", "cancel", "not approved", "not approve"];
    let yes = ["approved", "i approve", "we approve", "go ahead", "proceed", "accept", "confirmed", "sounds good", "yes"];
    if no.iter().any(|p| t.contains(p)) {
        Some(false)
    } else if yes.iter().any(|p| t.contains(p)) {
        Some(true)
    } else {
        None
    }
}

/// What a customer's answer to a quote says, in any language: the model reads it and the English words are a check.
/// When the two disagree it is a question for the estimator, never a changed contract; with the model unavailable
/// the English words decide alone, as before. Only what the customer just wrote counts, not the quote quoted below it.
fn answer(est_cfg: &Config, text: &str) -> Option<bool> {
    let fresh = fresh_text(text);
    let text = if fresh.trim().is_empty() { text } else { &fresh };
    let words = is_yes(text);
    let system = "A customer is answering a price quote for a change to their furniture order. The email can be in any language. Reply with ONLY one JSON object: {\"answer\": \"yes\" if they clearly accept the quote and want the change made, \"no\" if they clearly turn it down or cancel, \"other\" if they ask a question, ask for something different, or it is unclear}.";
    let Ok(v) = llm::call_model(est_cfg, "desk-answer", &[json!({"role": "system", "content": system}), json!({"role": "user", "content": text})]) else { return words };
    let read = match s(&v, "answer") {
        "yes" => Some(true),
        "no" => Some(false),
        "other" => None,
        _ => return words,
    };
    if words.is_none() || words == read { read } else { None }
}

fn case_for_reply(root: &Config, mail: &Mail) -> Option<Value> {
    let cases = load_cases(root);
    let token = mail.subject.split('[').nth(1).and_then(|r| r.split(']').next()).map(str::to_string);
    // Only the customer the case belongs to can answer it: case ids are
    // sequential, so the subject token alone is easy to forge.
    cases.into_iter().rev().find(|c| {
        s(c, "from").trim().eq_ignore_ascii_case(mail.from.trim())
            && match &token {
                Some(t) => s(c, "id") == t,
                None => matches!(s(c, "status"), "reply_sent" | "reply_held"),
            }
    })
}

/// Does this mail belong to an open estimating case?
pub fn is_case_reply(root: &Config, mail: &Mail) -> bool {
    mail.subject.contains("[EST-") && case_for_reply(root, mail).is_some()
}

/// The customer answered a quote. A yes amends the contract, sends it, and
/// leaves one sign-off for the estimator; a no closes the case; anything else
/// goes back to the estimator as a question.
pub fn handle_reply(root: &Config, est_cfg: &Config, mail: &Mail) -> Result<Value, String> {
    refresh(root, est_cfg);
    let case = case_for_reply(root, mail).ok_or("no open estimate matches that reply")?;
    let id = s(&case, "id").to_string();
    if s(&case, "status") != "reply_sent" {
        return Err(format!("{id} is {}: the customer can only answer a quote that was sent", s(&case, "status")));
    }
    match answer(est_cfg, &mail.body) {
        Some(false) => update_case(root, &id, |c| c["status"] = json!("declined")),
        None => {
            records::add_decision_with(&est_cfg.data_dir, "estimate_question", &format!("{} replied on {id} with a question", mail.from), None, "", json!({"detail": mail.body, "severity": "info", "case_id": id}));
            update_case(root, &id, |c| c["status"] = json!("needs_review"))
        }
        Some(true) => amend(root, est_cfg, &case),
    }
}

/// Apply a case's priced change to its contract as the next version and write that version's document.
/// Returns (contract id, version, document path, the contract).
fn issue_amendment(root: &Config, est_cfg: &Config, case: &Value, status: &str) -> Result<(String, i64, String, Value), String> {
    let book = read(&book_path(root), Value::Null);
    let id = s(case, "id").to_string();
    let est = &case["estimate"];
    let (cid, version, doc_rel, contract) = with_lock(root, || -> Result<_, String> {
        let mut all = read(&contracts_path(root), json!({}));
        let c = &mut all[s(case, "contract_id")];
        if c.is_null() {
            return Err("contract not found".to_string());
        }
        let delta = est["total_change_cents"].as_i64().unwrap_or(0);
        let prev = c["lines"].clone();
        for nl in est["new_lines"].as_array().into_iter().flatten() {
            let lines = c["lines"].as_array_mut().unwrap();
            match lines.iter_mut().find(|l| s(l, "sku") == s(nl, "sku")) {
                Some(l) => l["qty"] = nl["qty"].clone(),
                None => lines.push(nl.clone()),
            }
        }
        let v = c["version"].as_i64().unwrap_or(1) + 1;
        c["lines"] = json!(c["lines"].as_array().unwrap().iter().filter(|l| l["qty"].as_i64().unwrap_or(0) > 0).cloned().collect::<Vec<_>>());
        c["version"] = json!(v);
        c["status"] = json!(status);
        c["total_cents"] = json!(c["total_cents"].as_i64().unwrap_or(0) + delta);
        c["history"].as_array_mut().unwrap().push(json!({"version": v, "note": format!("Change order {id}"), "delta_cents": delta, "case": id, "prev_lines": prev}));
        let snapshot = c.clone();
        write(&contracts_path(root), &all)?;
        let rel = format!("contracts/{}-v{v}.md", s(&snapshot, "id"));
        Ok((s(&snapshot, "id").to_string(), v, rel, snapshot))
    })?;
    let full = est_cfg.workspace_dir.join(&doc_rel);
    std::fs::create_dir_all(full.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(&full, contract_doc(&contract, &book)).map_err(|e| e.to_string())?;
    Ok((cid, version, doc_rel, contract))
}

fn amend(root: &Config, est_cfg: &Config, case: &Value) -> Result<Value, String> {
    let cfg = config(root)?;
    let id = s(case, "id").to_string();
    let est = &case["estimate"];
    let (cid, version, doc_rel, contract) = issue_amendment(root, est_cfg, case, "issued")?;
    let total = money(contract["total_cents"].as_i64().unwrap_or(0));
    // In the language the customer wrote in (kept per language, so only the first one waits), English if that cannot be checked.
    let (body, _) = said(root, est_cfg, s(case, "language"), |say| {
        let thanks = say.t("Thank you for approving. Your amended contract {id} (version {version}) is attached. The new contract total is {total}.", &[("id", &cid), ("version", &version.to_string()), ("total", &total)]);
        format!("{}\n\n{thanks}\n\n{}\n[{id}]\n", hello(say, s(&contract, "contact")), s(&cfg, "signature"))
    });
    // The amended contract leaves without review only when the desk runs in auto mode.
    let connector = s(&cfg, if s(case, "mode") == "auto" { "auto_connector" } else { "draft_connector" });
    let (state, _) = send(est_cfg, connector, json!({"to": s(case, "from"), "subject": format!("Amended contract {cid} v{version} [{id}]"), "body": body}), Some(&doc_rel))?;
    let sign = records::add_decision_with(
        &est_cfg.data_dir,
        "estimate_signoff",
        &format!("Verify amended contract {cid} v{version} ({id}, {})", money(est["total_change_cents"].as_i64().unwrap_or(0))),
        Some(&doc_rel),
        "",
        json!({"detail": "The customer approved the quote and the amended contract was sent. Approve to verify it; deny to void it and send a retraction for your review.", "severity": "info", "case_id": id, "contract_id": cid, "version": version}),
    );
    update_case(root, &id, |c| {
        c["status"] = json!("amended");
        c["amendment"] = json!({"version": version, "file": doc_rel, "delivery": state, "signoff_decision_id": sign});
    })
}

/// Approve or deny the estimator's final sign-off.
pub fn settle_signoff(root: &Config, est_cfg: &Config, decision: &Value, approve: bool) -> String {
    let id = s(decision, "case_id");
    let cid = s(decision, "contract_id");
    let res = with_lock(root, || -> Result<i64, String> {
        let mut all = read(&contracts_path(root), json!({}));
        let c = &mut all[cid];
        if approve {
            c["status"] = json!("verified");
        } else {
            // Undo the amendment: restore the line quantities and total recorded before it.
            let h = c["history"].as_array().and_then(|h| h.last()).cloned().ok_or("no history")?;
            c["lines"] = h["prev_lines"].clone();
            c["total_cents"] = json!(c["total_cents"].as_i64().unwrap_or(0) - h["delta_cents"].as_i64().unwrap_or(0));
            let v = c["version"].as_i64().unwrap_or(1) + 1;
            c["version"] = json!(v);
            c["status"] = json!("reverted");
            c["history"].as_array_mut().unwrap().push(json!({"version": v, "note": format!("Estimator voided {id}"), "delta_cents": -h["delta_cents"].as_i64().unwrap_or(0), "prev_lines": null}));
        }
        let v = c["version"].as_i64().unwrap_or(0);
        write(&contracts_path(root), &all)?;
        Ok(v)
    });
    let v = match res {
        Ok(v) => v,
        Err(e) => return format!("Sign-off recorded but the contract could not be updated: {e}"),
    };
    let _ = update_case(root, id, |c| c["status"] = json!(if approve { "verified" } else { "voided" }));
    if approve {
        let handoff = crate::desk::orders::hand_off(root, cid);
        return format!("Verified. Contract {cid} v{v} stands. {handoff}");
    }
    let cfg = config(root).unwrap_or(Value::Null);
    let case = load_cases(root).into_iter().find(|c| s(c, "id") == id).unwrap_or(Value::Null);
    let body = format!("Hi,\n\nPlease disregard the amended contract we sent for {id}: our estimator is revising it. We will follow up shortly.\n\n{}\n[{id}]\n", s(&cfg, "signature"));
    let _ = send(est_cfg, s(&cfg, "draft_connector"), json!({"to": s(&case, "from"), "subject": format!("Please disregard amended contract {cid} [{id}]"), "body": body}), None);
    format!("Voided. Contract {cid} is back to its earlier terms (v{v}); a retraction email is waiting for your approval.")
}

/// Bring held-reply cases up to date with what the estimator decided.
pub fn refresh(root: &Config, est_cfg: &Config) {
    let decisions = records::load_decisions(&est_cfg.data_dir);
    for c in load_cases(root).iter().filter(|c| s(c, "status") == "reply_held") {
        let d = decisions.iter().find(|d| d["id"] == c["reply"]["decision_id"]);
        let next = match d.map(|d| s(d, "status")) {
            Some("approved") => "reply_sent",
            Some("denied") | Some("rejected") => "reply_denied",
            _ => continue,
        };
        let _ = update_case(root, s(c, "id"), |c| c["status"] = json!(next));
    }
}

// ---------------------------------------------------------------------------
// Change packets: one yes for the quote, the manufacturer and the customer
// ---------------------------------------------------------------------------

/// A company that files changes with the manufacturer sets `manufacturer_connector` (a connector in the estimator's
/// data dir that is held for approval like any other). A priced change then waits as ONE card; a yes does all three
/// steps in this order: file with the manufacturer (the step that can fail outside), update the quote, tell the
/// customer. It is held even when the desk sends quotes by itself, because it commits the company.
pub const PACKET: &str = "change_packet";

fn how_much(cents: i64) -> String {
    format!("{} {}", money(cents.abs()), if cents < 0 { "less" } else { "more" })
}

/// What the customer is told once the change is made. It carries no case token: a reply to it is a new request.
fn change_reply(cfg: &Value, contract: &Value, est: &Value, say: &Say) -> String {
    let about = [s(contract, "project"), s(contract, "customer")].into_iter().find(|x| !x.is_empty()).unwrap_or("your order");
    let total = |label: &str, key: &str| say.t(label, &[("amount", &money(est[key].as_i64().unwrap_or(0)))]);
    format!(
        "{}\n\n{}\n\n{}\n{}\n{}\n{}\n\n{}\n\n{}\n",
        hello(say, s(contract, "contact")),
        say.t("Thanks for the change request on {about}. We have made the change on contract {id} (now version {version}):", &[("about", about), ("id", s(contract, "id")), ("version", &(contract["version"].as_i64().unwrap_or(1) + 1).to_string())]),
        change_lines(est, say),
        total("Change total: {amount}", "total_change_cents"),
        total("Contract total before: {amount}", "old_total_cents"),
        total("New contract total: {amount}", "new_total_cents"),
        say.t("The amended contract is attached and the change is with the manufacturer. If anything here is not what you meant, reply to this email and we will put it right.", &[]),
        s(cfg, "signature"),
    )
}

/// The estimator's one card for a worked-out change. The case holds everything it will do. `retry` leads the card
/// with why it is back.
fn packet_card(est_cfg: &Config, case: &Value, retry: &str) -> String {
    let (e, p) = (&case["estimate"], &case["packet"]);
    let delta = e["total_change_cents"].as_i64().unwrap_or(0);
    let changes: Vec<String> = e["lines"].as_array().into_iter().flatten().map(|l| format!("{} {} to {}", s(l, "name"), l["from"], l["to"])).collect();
    let said: String = s(case, "request").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut steps: Vec<(String, bool)> = Vec::new();
    if s(p, "matched") == "message" {
        steps.push((format!("Check first: this came from {}, not {}. It was matched by the job number in the message.", s(case, "from"), s(&case["reply"], "to")), false));
    }
    let lang = s(case, "language");
    let of = if lang.is_empty() { String::new() } else { format!(" ({lang})") };
    steps.push((format!("They wrote{of}: \"{}{}\"", said.chars().take(200).collect::<String>(), if said.chars().count() > 200 { "..." } else { "" }), false));
    steps.push((format!("Update the quote for {} (job {}): {}. New total {}, {}.", s(p, "customer"), s(p, "job"), changes.join(", "), money(e["new_total_cents"].as_i64().unwrap_or(0)), how_much(delta)), false));
    steps.push((format!("File the change with the manufacturer (order {}).", s(p, "job")), true));
    let how = match (lang.is_empty(), s(&case["reply"], "language")) {
        (true, _) => String::new(),
        (false, "") => format!(" (in English: the {lang} version could not be checked, so it was not used)"),
        (false, l) => format!(" in {l}"),
    };
    steps.push((format!("Reply to {}{how} with the new total and the amended contract.", s(p, "contact")), true));
    let steps: Vec<Value> = steps.iter().enumerate().map(|(i, (text, later))| json!({"id": format!("s{i}"), "text": text, "later": later})).collect();
    let summary = format!("{retry}Change for {}: {}. One yes updates the quote, files it with the manufacturer and replies.", s(p, "customer"), how_much(delta));
    records::add_decision_with(&est_cfg.data_dir, PACKET, &summary, None, "", json!({
        "title": format!("Make the change for {}?", s(p, "customer")), "yes": "Do all three", "no": "Not now",
        "steps": steps, "detail": s(&case["reply"], "body"), "severity": "warning", "case_id": s(case, "id"),
        // The reply, so the card can show it and the estimator can reword it before the yes (like any held mail).
        "payload": {"to": case["reply"]["to"], "subject": case["reply"]["subject"], "body": case["reply"]["body"]},
    }))
}

fn hold_change(root: &Config, est_cfg: &Config, cfg: &Value, id: &str, mail: &Mail, contract: &Value, est: &Value, language: &str) -> Result<Value, String> {
    let matched = if s(contract, "contact_email").eq_ignore_ascii_case(&mail.from) { "sender" } else { "message" };
    let (body, translated) = said(root, est_cfg, language, |say| change_reply(cfg, contract, est, say));
    let subject = format!("Re: {}", mail.subject.trim_start_matches("Re: "));
    let case = update_case(root, id, |c| {
        c["status"] = json!("change_held");
        c["estimate"] = est.clone();
        c["language"] = json!(language);
        // `language` on the reply is the one it is really written in: empty means English.
        c["reply"] = json!({"to": s(contract, "contact_email"), "subject": subject, "body": body, "language": if translated { language } else { "" }});
        c["packet"] = json!({"matched": matched, "job": s(contract, "id"), "customer": s(contract, "customer"), "contact": s(contract, "contact"), "base_version": contract["version"]});
    })?;
    let card = packet_card(est_cfg, &case, "");
    update_case(root, id, |c| c["reply"]["decision_id"] = json!(card))
}

/// The estimator's yes or no on a change card; `None` for any other kind of decision.
pub fn settle_packet(root: &Config, est_cfg: &Config, decision: &Value, approve: bool) -> Option<String> {
    if s(decision, "kind") != PACKET {
        return None;
    }
    let id = s(decision, "case_id");
    let Some(case) = load_cases(root).into_iter().find(|c| s(c, "id") == id && s(c, "status") == "change_held" && s(&c["reply"], "decision_id") == s(decision, "id")) else {
        return Some("This change was already dealt with, so nothing more was done.".to_string());
    };
    if !approve {
        let _ = update_case(root, id, |c| c["status"] = json!("change_denied"));
        return Some("You said no: nothing was changed, filed or sent.".to_string());
    }
    let now = read(&contracts_path(root), json!({}))[s(&case["packet"], "job")]["version"].clone();
    if now != case["packet"]["base_version"] {
        let _ = update_case(root, id, |c| c["status"] = json!("needs_review"));
        return Some(format!("Nothing was done: job {} changed after this was worked out (it is version {now} now). Ask for the change again to price it afresh.", s(&case["packet"], "job")));
    }
    Some(match carry_out(root, est_cfg, &case, &decision["payload"]) {
        Ok(done) => done,
        // Nothing has changed yet: a manufacturer's page that was down for a minute must not end the job.
        Err(why) => {
            let mut again = case.clone();
            again["reply"]["body"] = decision["payload"]["body"].clone();
            again["reply"]["decision_id"] = json!(packet_card(est_cfg, &again, &format!("Try again, it did not go through ({why}). ")));
            let _ = update_case(root, id, |c| c["reply"] = again["reply"].clone());
            format!("Nothing was changed: {why}. A new card is waiting so you can try again.")
        }
    })
}

/// The three steps after a yes. `reply` is the mail as the estimator left it on the card. `Err` only while nothing at all has been done.
fn carry_out(root: &Config, est_cfg: &Config, case: &Value, reply: &Value) -> Result<String, String> {
    let (cfg, id, e, p) = (config(root)?, s(case, "id"), &case["estimate"], &case["packet"]);
    let lines: Vec<Value> = e["lines"].as_array().into_iter().flatten().map(|l| json!({"sku": l["sku"], "name": l["name"], "from": l["from"], "to": l["to"]})).collect();
    let filing = json!({
        "approval_summary": format!("File the change for {} on the manufacturer's page", s(p, "customer")),
        "order_id": s(p, "job"), "customer": s(p, "customer"), "from_version": p["base_version"], "to_version": p["base_version"].as_i64().unwrap_or(1) + 1,
        "changes": lines, "change_cents": e["total_change_cents"], "new_total_cents": e["new_total_cents"],
        "source": "customer change request", "notes": format!("Prepared by the estimator's agent from the customer's email. Case {id}."),
    });
    let sent = connectors::invoke_approved(est_cfg, s(&cfg, "manufacturer_connector"), &filing, None)?;
    let filed = serde_json::from_str::<Value>(&sent.response_preview).ok().map(|v| s(&v, "change_id").to_string()).filter(|c| !c.is_empty()).unwrap_or_else(|| "filed".to_string());
    // The one yes also stands for the estimator's sign-off and the customer's go-ahead, so the job's own people get their cards.
    let (cid, version, doc_rel, contract) = match issue_amendment(root, est_cfg, case, "verified") {
        Ok(done) => done,
        Err(why) => {
            let _ = update_case(root, id, |c| c["status"] = json!("needs_review"));
            return Ok(format!("The change is filed with the manufacturer ({filed}) but the quote could not be updated: {why}. Nothing was sent to the customer."));
        }
    };
    let handoff = crate::desk::orders::hand_off(root, &cid);
    let draft = s(&cfg, "draft_connector");
    let delivery = if draft.is_empty() { "not_connected".to_string() } else { connectors::invoke_approved(est_cfg, draft, reply, Some(&doc_rel)).map_or_else(|e| format!("failed: {e}"), |_| "sent".to_string()) };
    let _ = update_case(root, id, |c| {
        c["status"] = json!("change_filed");
        c["reply"]["body"] = reply["body"].clone();
        c["filing"] = json!({"id": filed, "status": "filed"});
        c["amendment"] = json!({"version": version, "file": doc_rel});
        c["reply"]["delivery"] = json!(delivery);
    });
    let told = match delivery.as_str() {
        "sent" => format!("{} has the reply", s(p, "contact")),
        "not_connected" => "the reply is written for a person to send".to_string(),
        d => format!("the reply to the customer did not go ({d}); it is saved on the case"),
    };
    Ok(format!("Done. {cid} is now version {version} ({}), the change is filed with the manufacturer ({filed}) and {told}. {handoff}", money(contract["total_cents"].as_i64().unwrap_or(0))))
}

/// Switch how replies leave: `draft` (held for the estimator) or `auto` (sent now, needs `confirm`).
pub fn set_mode(root: &Config, mode: &str, confirm: bool) -> Result<Value, String> {
    if !matches!(mode, "draft" | "auto") {
        return Err("mode must be draft or auto".to_string());
    }
    if mode == "auto" && !confirm {
        return Err("sending replies automatically needs confirm: true".to_string());
    }
    with_lock(root, || {
        let mut cfg = config(root)?;
        cfg["default_mode"] = json!(mode);
        write(&config_path(root), &cfg)?;
        Ok(cfg)
    })
}

pub fn list(root: &Config, est_cfg: &Config) -> Value {
    refresh(root, est_cfg);
    json!({
        "cases": load_cases(root),
        "contracts": read(&contracts_path(root), json!({})),
        "config": read(&config_path(root), Value::Null),
    })
}

// ---------------------------------------------------------------------------
// Demo data
// ---------------------------------------------------------------------------

/// The demo price book (made-up items and prices, all in cents).
pub fn demo_price_book() -> Value {
    json!({
        "items": [
            {"sku": "CH-STK", "name": "Stackable classroom chair", "aliases": ["chair", "chairs", "classroom chair", "classroom chairs"], "unit_cents": 6800, "install_cents": 0},
            {"sku": "DK-ADJ", "name": "Adjustable student desk", "aliases": ["desk", "desks", "student desk", "student desks"], "unit_cents": 14200, "install_cents": 1800},
            {"sku": "SH-LIB", "name": "Library shelving unit (7 ft, double-faced)", "aliases": ["shelving", "shelf", "shelves", "shelving unit", "shelving units"], "unit_cents": 48500, "install_cents": 9500},
            {"sku": "BL-15", "name": "Telescopic bleacher section (15 row)", "aliases": ["bleacher", "bleachers", "bleacher section", "bleacher sections"], "unit_cents": 1425000, "install_cents": 210000},
            {"sku": "AU-SEAT", "name": "Upholstered auditorium seat", "aliases": ["auditorium seat", "auditorium seats"], "unit_cents": 23500, "install_cents": 4500},
            {"sku": "WB-48", "name": "Whiteboard 4x8 ft", "aliases": ["whiteboard", "whiteboards"], "unit_cents": 31000, "install_cents": 6000}
        ],
        "rules": {"change_fee_bps": 200, "change_fee_min_cents": 7500, "restock_bps": 1000, "volume_discount": [{"min_units": 100, "pct_bps": 300}]}
    })
}

/// Install fake-but-realistic estimating data and the two connectors (one that
/// holds mail for approval, one that sends). `smtp` carries host, port,
/// security, username and password for the mailbox the demo sends from.
pub fn seed_demo(root: &Config, est_cfg: &Config, smtp: &Value) -> Result<Value, String> {
    write(&book_path(root), &demo_price_book())?;
    write(&contracts_path(root), &json!({
        "C-2026-0412": {"id": "C-2026-0412", "customer": "Maple Grove Regional High School", "contact": "Karen Doyle", "contact_email": "kdoyle@maplegrove-schools.example", "project": "Library and classroom refresh", "version": 1, "status": "verified", "total_cents": 2_108_000, "lines": [{"sku": "CH-STK", "qty": 120}, {"sku": "DK-ADJ", "qty": 30}, {"sku": "SH-LIB", "qty": 14}], "history": [{"version": 1, "note": "Original contract", "delta_cents": 2_108_000}]},
        "C-2026-0377": {"id": "C-2026-0377", "customer": "Westbrook Athletic Boosters", "contact": "Tom Reyes", "contact_email": "treyes@westbrook-athletics.example", "project": "Gym bleacher replacement", "version": 1, "status": "verified", "total_cents": 8_175_000, "lines": [{"sku": "BL-15", "qty": 5}], "history": [{"version": 1, "note": "Original contract", "delta_cents": 8_175_000}]}
    }))?;
    let ids = sending_connectors(est_cfg, smtp, &Value::Null)?;
    let cfg = json!({"estimator": "dana-whitfield", "draft_connector": ids[0], "auto_connector": ids[1], "default_mode": "draft", "signature": "Dana Whitfield\nEstimating"});
    write(&config_path(root), &cfg)?;
    Ok(cfg)
}

/// The two outgoing connectors in the estimator's data dir: one holds replies for
/// approval, one sends. `smtp` carries host, port, security, username, password
/// and from. `prev` is the existing config, so saving again updates in place.
fn sending_connectors(est_cfg: &Config, smtp: &Value, prev: &Value) -> Result<[String; 2], String> {
    let policy = crate::load_workspace_policy(&est_cfg.data_dir);
    let mut ids = [String::new(), String::new()];
    for (i, (name, approval, key)) in [("Estimating reply (held for approval)", true, "draft_connector"), ("Estimating reply (auto-send)", false, "auto_connector")].into_iter().enumerate() {
        let mut body = json!({"name": name, "kind": "smtp_relay", "require_approval": approval, "smtp_config": {
            "host": smtp["host"], "port": smtp["port"], "security": smtp["security"],
            "username_secret_key": "est_smtp_user", "password_secret_key": "est_smtp_pass",
            "from_addr": smtp["from"]}, "secrets": {"est_smtp_user": smtp["username"], "est_smtp_pass": smtp["password"]}});
        if !s(prev, key).is_empty() {
            body["id"] = prev[key].clone();
        }
        let (v, _) = connectors::upsert_outbound_connector(&est_cfg.data_dir, &body, &policy).map_err(|(_, e)| e)?;
        ids[i] = s(&v, "id").to_string();
    }
    Ok(ids)
}

/// Demo: turn on change packets with a connector (held for approval like any other) that files on the stand-in
/// manufacturer's page.
pub fn seed_manufacturer(root: &Config, est_cfg: &Config, portal_url: &str) -> Result<Value, String> {
    let body = json!({"name": "Manufacturer order changes (held for approval)", "kind": "http_webhook", "method": "POST", "url": format!("{}/api/changes", portal_url.trim_end_matches('/')), "require_approval": true});
    let (c, _) = connectors::upsert_outbound_connector(&est_cfg.data_dir, &body, &crate::load_workspace_policy(&est_cfg.data_dir)).map_err(|(_, e)| e)?;
    with_lock(root, || {
        let mut cfg = config(root)?;
        cfg["manufacturer_connector"] = c["id"].clone();
        write(&config_path(root), &cfg).map(|_| cfg)
    })
}

// ---------------------------------------------------------------------------
// Setup: what a real company fills in
// ---------------------------------------------------------------------------

fn slug(name: &str) -> String {
    name.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join("-")
}

/// "$14,250.50" -> 1425050 cents.
fn cents(t: &str) -> Option<i64> {
    let t = t.trim().trim_start_matches('$').replace([',', '$', ' '], "");
    let (d, c) = t.split_once('.').unwrap_or((&t, "0"));
    let c = format!("{c:0<2}");
    (!d.is_empty() || c != "00").then_some(())?;
    Some(d.parse::<i64>().unwrap_or(0) * 100 + c.get(..2)?.parse::<i64>().ok()?).filter(|n| *n >= 0 && d.chars().all(|ch| ch.is_ascii_digit()))
}

/// One item per line: name, price, install price (optional), other words
/// customers use separated by "/" (optional). Comma or tab separated, so a
/// spreadsheet paste works; thousands commas like "$14,250" are understood.
pub fn parse_price_lines(text: &str) -> Result<Vec<Value>, String> {
    let mut items: Vec<Value> = Vec::new();
    for (n, line) in text.lines().map(str::trim).enumerate().filter(|(_, l)| !l.is_empty()) {
        let raw: Vec<&str> = if line.contains('\t') { line.split('\t').collect() } else { line.split(',').collect() };
        let mut f: Vec<String> = Vec::new();
        for part in raw {
            let p = part.trim();
            let thousands = p.len() >= 3 && p[..3].chars().all(|c| c.is_ascii_digit()) && (p.len() == 3 || p[3..].starts_with('.'));
            match f.last_mut() {
                Some(prev) if thousands && prev.ends_with(|c: char| c.is_ascii_digit()) && cents(prev).is_some() => prev.push_str(p),
                _ => f.push(p.to_string()),
            }
        }
        let bad = |what: &str| format!("Line {}: {what} (\"{line}\")", n + 1);
        let name = f.first().filter(|x| !x.is_empty()).ok_or_else(|| bad("starts with the item name"))?;
        let unit = f.get(1).and_then(|x| cents(x)).ok_or_else(|| bad("the second part should be the price"))?;
        let install = match f.get(2).map(|x| x.trim()).filter(|x| !x.is_empty()) {
            Some(x) => cents(x).ok_or_else(|| bad("the third part should be the install price, or leave it out"))?,
            None => 0,
        };
        let sku = slug(name);
        if sku.is_empty() || items.iter().any(|i| s(i, "sku") == sku) {
            return Err(bad("each item needs its own name"));
        }
        let lower = name.to_lowercase();
        let mut aliases = vec![lower.clone(), format!("{lower}s")];
        for a in f.get(3).map(|x| x.as_str()).unwrap_or("").split(['/', ';']).map(|a| a.trim().to_lowercase()).filter(|a| !a.is_empty()) {
            if !aliases.contains(&a) {
                aliases.push(a);
            }
        }
        items.push(json!({"sku": sku, "name": name, "aliases": aliases, "unit_cents": unit, "install_cents": install}));
    }
    Ok(items)
}

/// The price book back as the lines an admin typed.
fn price_lines(book: &Value) -> String {
    let dollars = |c: i64| if c % 100 == 0 { format!("{}", c / 100) } else { format!("{}.{:02}", c / 100, c % 100) };
    book["items"].as_array().into_iter().flatten().map(|i| {
        let lower = s(i, "name").to_lowercase();
        let extra: Vec<&str> = i["aliases"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).filter(|a| *a != lower && *a != format!("{lower}s")).collect();
        let mut l = format!("{}, {}, {}", s(i, "name"), dollars(i["unit_cents"].as_i64().unwrap_or(0)), dollars(i["install_cents"].as_i64().unwrap_or(0)));
        if !extra.is_empty() {
            l.push_str(&format!(", {}", extra.join(" / ")));
        }
        l
    }).collect::<Vec<_>>().join("\n")
}

/// What the setup form shows: the settings, the price book as lines, and whether replies can go out.
pub fn setup_view(root: &Config) -> Value {
    let cfg = read(&config_path(root), Value::Null);
    let rules = &read(&book_path(root), Value::Null)["rules"];
    json!({
        "estimator": s(&cfg, "estimator"),
        "signature": s(&cfg, "signature"),
        "prices": price_lines(&read(&book_path(root), Value::Null)),
        "change_fee_pct": rules["change_fee_bps"].as_i64().unwrap_or(0) as f64 / 100.0,
        "restock_pct": rules["restock_bps"].as_i64().unwrap_or(0) as f64 / 100.0,
        "sending": !s(&cfg, "draft_connector").is_empty(),
        "mail_send_on": connectors::mail_send_enabled(),
    })
}

/// Save who estimates, their signature, the price book and fees, and (optionally)
/// the mailbox replies go out from. Contracts keep pointing at real items: an
/// item still on a contract cannot be dropped from the price book.
pub fn setup(root: &Config, est_cfg: &Config, body: &Value) -> Result<Value, String> {
    let estimator = s(body, "estimator").to_string();
    let pct = |k: &str, prev: i64| -> Result<i64, String> {
        match body[k].as_f64() {
            None => Ok(prev),
            Some(p) if (0.0..=100.0).contains(&p) => Ok((p * 100.0).round() as i64),
            Some(_) => Err("fees are a percent between 0 and 100".to_string()),
        }
    };
    with_lock(root, || {
        let prev = read(&config_path(root), Value::Null);
        let mut book = read(&book_path(root), json!({"items": [], "rules": {"change_fee_bps": 0, "change_fee_min_cents": 0, "restock_bps": 0, "volume_discount": []}}));
        if let Some(text) = body["prices"].as_str() {
            let items = parse_price_lines(text)?;
            let contracts = read(&contracts_path(root), json!({}));
            for c in contracts.as_object().into_iter().flat_map(|m| m.values()) {
                for l in c["lines"].as_array().into_iter().flatten() {
                    if !items.iter().any(|i| s(i, "sku") == s(l, "sku")) {
                        let was = item(&book, s(l, "sku")).map_or(s(l, "sku"), |i| s(i, "name"));
                        return Err(format!("{was} is on {}'s job, so keep it in the price list", s(c, "customer")));
                    }
                }
            }
            book["items"] = json!(items);
        }
        book["rules"]["change_fee_bps"] = json!(pct("change_fee_pct", book["rules"]["change_fee_bps"].as_i64().unwrap_or(0))?);
        book["rules"]["restock_bps"] = json!(pct("restock_pct", book["rules"]["restock_bps"].as_i64().unwrap_or(0))?);
        // Connectors live with the estimator, so a new estimator needs the mailbox again.
        let same = s(&prev, "estimator") == estimator;
        let [draft, auto] = if body["smtp"]["host"].as_str().is_some_and(|h| !h.trim().is_empty()) {
            sending_connectors(est_cfg, &body["smtp"], if same { &prev } else { &Value::Null })?
        } else if same {
            [s(&prev, "draft_connector").to_string(), s(&prev, "auto_connector").to_string()]
        } else {
            [String::new(), String::new()]
        };
        // Like the mailbox, the manufacturer connection lives with the estimator.
        let manufacturer = match body["manufacturer_connector"].as_str().map(str::trim) {
            Some(m) => m,
            None if same => s(&prev, "manufacturer_connector"),
            None => "",
        };
        if !manufacturer.is_empty() && connectors::load_connector_kind(&est_cfg.data_dir, manufacturer).is_none() {
            return Err("that manufacturer connection does not exist yet: make it on the Connectors page first".to_string());
        }
        let cfg = json!({
            "estimator": estimator,
            "draft_connector": draft,
            "auto_connector": auto,
            "default_mode": if same && s(&prev, "default_mode") == "auto" { "auto" } else { "draft" },
            "signature": body["signature"].as_str().map(str::trim).unwrap_or(s(&prev, "signature")),
            "manufacturer_connector": manufacturer,
        });
        write(&book_path(root), &book)?;
        write(&config_path(root), &cfg)?;
        Ok(setup_view(root))
    })
}

/// Add a customer's job so their change emails can be priced: customer, contact,
/// their email, the project, and what they bought ("120 chairs, 30 desks").
pub fn add_contract(root: &Config, body: &Value) -> Result<Value, String> {
    let (customer, email) = (s(body, "customer").trim(), s(body, "contact_email").trim().to_lowercase());
    if customer.is_empty() || !email.contains('@') {
        return Err("a job needs the customer and their email".to_string());
    }
    let book = read(&book_path(root), Value::Null);
    let text = s(body, "items").split([',', '\n']).map(|c| format!("add {}", c.trim())).collect::<Vec<_>>().join("; ");
    let (found, unresolved) = parse_changes(&book, &text);
    if !unresolved.is_empty() {
        return Err(format!("Give a number for: {}", unresolved.join(", ")));
    }
    if found.is_empty() {
        return Err("List what they bought, like \"120 chairs, 30 desks\", using names from the price list".to_string());
    }
    let lines: Vec<Value> = found.iter().map(|(sku, _, q)| json!({"sku": sku, "qty": q})).collect();
    let total: i64 = found.iter().map(|(sku, _, q)| item(&book, sku).map_or(0, |i| (i["unit_cents"].as_i64().unwrap_or(0) + i["install_cents"].as_i64().unwrap_or(0)) * q)).sum();
    with_lock(root, || {
        let mut all = read(&contracts_path(root), json!({}));
        if all.as_object().is_some_and(|m| m.values().any(|c| s(c, "contact_email") == email)) {
            return Err(format!("{email} already has a job on file"));
        }
        let id = format!("C-{:04}", all.as_object().map_or(0, |m| m.len()) + 1);
        let c = json!({"id": id, "customer": customer, "contact": s(body, "contact").trim(), "contact_email": email, "project": s(body, "project").trim(), "version": 1, "status": "verified", "total_cents": total, "lines": lines, "history": [{"version": 1, "note": "Original contract", "delta_cents": total}]});
        all[&id] = c.clone();
        write(&contracts_path(root), &all)?;
        Ok(c)
    })
}
