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
use crate::{records, Config};
use serde_json::{json, Value};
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
                let parsed = if let Some(j) = back {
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

fn quote_body(cfg: &Value, contract: &Value, est: &Value, case_id: &str) -> String {
    let mut b = format!("Hi {},\n\nThanks for the change request on {}. Here is the price of the change against contract {}:\n\n", first_name(s(contract, "contact")), s(contract, "project"), s(contract, "id"));
    for l in est["lines"].as_array().into_iter().flatten() {
        b += &format!("  {}: {} -> {} ({:+}): {}\n", s(l, "name"), l["from"], l["to"], l["delta"].as_i64().unwrap_or(0), money(l["amount_cents"].as_i64().unwrap_or(0)));
    }
    b += &format!(
        "  Change-order handling fee: {}\n\nChange total: {}\nContract total today: {}\nContract total if you approve: {}\n\nReply \"approved\" to this email and we will issue the amended contract right away. Lead times stay as quoted unless we tell you otherwise.\n\n{}\n[{case_id}]\n",
        money(est["fee_cents"].as_i64().unwrap_or(0)),
        money(est["total_change_cents"].as_i64().unwrap_or(0)),
        money(est["old_total_cents"].as_i64().unwrap_or(0)),
        money(est["new_total_cents"].as_i64().unwrap_or(0)),
        s(cfg, "signature"),
    );
    b
}

fn clarify_body(cfg: &Value, who: &str, unresolved: &[String], known_contract: bool, case_id: &str) -> String {
    let mut b = format!("Hi {},\n\nThanks for reaching out. ", first_name(who));
    if !known_contract {
        b += "I could not match your email address to an open contract. Could you send the contract number or project name?\n";
    } else if unresolved.is_empty() {
        b += "I could not find a specific item and quantity in your note. Which items would you like changed, and to what quantities?\n";
    } else {
        b += &format!("To price this exactly I need the new quantity (or how many to add or remove) for: {}.\n", unresolved.join(", "));
    }
    format!("{b}\n{}\n[{case_id}]\n", s(cfg, "signature"))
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

fn update_case(root: &Config, id: &str, f: impl FnOnce(&mut Value)) -> Result<Value, String> {
    with_lock(|| {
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
        Err("estimating is not set up yet (seed the demo or configure a connector)".to_string())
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
    match connectors::invoke_connector(est_cfg, connector, &payload, attachment, "")? {
        InvokeOutcome::Delivered(_) => Ok(("sent".to_string(), None)),
        InvokeOutcome::Held { decision_id, .. } => Ok(("held".to_string(), Some(decision_id))),
    }
}

fn new_case(root: &Config, mode: &str, mail: &Mail, contract_id: &str) -> Value {
    with_lock(|| {
        let mut cases = load_cases(root);
        let id = format!("EST-{:04}", cases.len() + 1);
        let c = json!({"id": id, "ts": records::now_millis(), "mode": mode, "from": mail.from, "subject": mail.subject, "request": mail.body, "contract_id": contract_id, "status": "new"});
        cases.push(c.clone());
        let _ = save_cases(root, &cases);
        c
    })
}

fn find_contract(root: &Config, from: &str) -> Option<Value> {
    let from = from.to_lowercase();
    read(&contracts_path(root), json!({})).as_object()?.values().find(|c| s(c, "contact_email").to_lowercase() == from).cloned()
}

/// A customer wrote asking for a change. `mode` is `"draft"` (reply held for
/// the estimator) or `"auto"` (reply sent now). Never auto-sends a price it
/// could not fully derive: unclear requests become a held clarifying draft.
pub fn handle_request(root: &Config, est_cfg: &Config, mode: &str, mail: &Mail) -> Result<Value, String> {
    let cfg = config(root)?;
    let book = read(&book_path(root), Value::Null);
    let contract = find_contract(root, &mail.from);
    let case = new_case(root, mode, mail, contract.as_ref().map(|c| s(c, "id")).unwrap_or(""));
    let id = s(&case, "id").to_string();
    let (changes, unresolved) = parse_changes(&book, &format!("{} . {}", mail.subject, mail.body));
    let priced = match (&contract, changes.is_empty() || !unresolved.is_empty()) {
        (Some(c), false) => estimate(&book, c, &changes).map(|e| (c, e)).ok(),
        _ => None,
    };
    let subject = format!("Re: {} [{id}]", mail.subject.trim_start_matches("Re: "));
    let (connector, body, est) = match &priced {
        Some((c, e)) => (
            s(&cfg, if mode == "auto" { "auto_connector" } else { "draft_connector" }),
            quote_body(&cfg, c, e, &id),
            Some(e.clone()),
        ),
        None => (s(&cfg, "draft_connector"), clarify_body(&cfg, &mail.from, &unresolved, contract.is_some(), &id), None),
    };
    let (state, decision) = send(est_cfg, connector, json!({"to": mail.from, "subject": subject, "body": body}), None)?;
    let status = match (&est, state.as_str()) {
        (None, _) => "needs_review",
        (_, "sent") => "reply_sent",
        _ => "reply_held",
    };
    update_case(root, &id, |c| {
        c["status"] = json!(status);
        c["estimate"] = est.clone().unwrap_or(Value::Null);
        c["reply"] = json!({"subject": subject, "body": body, "decision_id": decision, "delivery": state});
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
    match is_yes(&mail.body) {
        Some(false) => update_case(root, &id, |c| c["status"] = json!("declined")),
        None => {
            records::add_decision_with(&est_cfg.data_dir, "estimate_question", &format!("{} replied on {id} with a question", mail.from), None, "", json!({"detail": mail.body, "severity": "info", "case_id": id}));
            update_case(root, &id, |c| c["status"] = json!("needs_review"))
        }
        Some(true) => amend(root, est_cfg, &case),
    }
}

fn amend(root: &Config, est_cfg: &Config, case: &Value) -> Result<Value, String> {
    let cfg = config(root)?;
    let book = read(&book_path(root), Value::Null);
    let id = s(case, "id").to_string();
    let est = &case["estimate"];
    let (cid, version, doc_rel, contract) = with_lock(|| -> Result<_, String> {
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
        c["status"] = json!("issued");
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
    let body = format!("Hi {},\n\nThank you for approving. Your amended contract {cid} (version {version}) is attached. The new contract total is {}.\n\n{}\n[{id}]\n", first_name(s(&contract, "contact")), money(contract["total_cents"].as_i64().unwrap_or(0)), s(&cfg, "signature"));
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
    let res = with_lock(|| -> Result<i64, String> {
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

/// Switch how replies leave: `draft` (held for the estimator) or `auto` (sent now, needs `confirm`).
pub fn set_mode(root: &Config, mode: &str, confirm: bool) -> Result<Value, String> {
    if !matches!(mode, "draft" | "auto") {
        return Err("mode must be draft or auto".to_string());
    }
    if mode == "auto" && !confirm {
        return Err("sending replies automatically needs confirm: true".to_string());
    }
    with_lock(|| {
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
    let policy = crate::load_workspace_policy(&est_cfg.data_dir);
    let mut ids = Vec::new();
    for (name, approval) in [("Estimating reply (held for approval)", true), ("Estimating reply (auto-send)", false)] {
        let (v, _) = connectors::upsert_outbound_connector(
            &est_cfg.data_dir,
            &json!({"name": name, "kind": "smtp_relay", "require_approval": approval, "smtp_config": {
                "host": smtp["host"], "port": smtp["port"], "security": smtp["security"],
                "username_secret_key": "est_smtp_user", "password_secret_key": "est_smtp_pass",
                "from_addr": smtp["from"]}, "secrets": {"est_smtp_user": smtp["username"], "est_smtp_pass": smtp["password"]}}),
            &policy,
        )
        .map_err(|(_, e)| e)?;
        ids.push(s(&v, "id").to_string());
    }
    let cfg = json!({"estimator": "dana-whitfield", "draft_connector": ids[0], "auto_connector": ids[1], "default_mode": "draft", "signature": "Dana Whitfield\nEstimating, Demo Furnishings Co.\n(555) 010-0142"});
    write(&config_path(root), &cfg)?;
    Ok(cfg)
}
