//! Estimate to order. When a contract is signed off, the people who have to act on it each get
//! one short card with their part in plain words: the warehouse gets the goods to ready, the
//! installers get the jobs to schedule, billing gets the invoice to raise. Nothing is sent to a
//! customer from here; a person taps Done, or says there is a problem and the estimator is told.

use super::{desk_dir, estimating, mail, read, s, with_lock, write};
use crate::{records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

pub const TASK: &str = "order_task";
const NOTE: &str = "order_note";

/// Part id, label, and the duty words that say who in the directory owns it.
const PARTS: [(&str, &str, &[&str]); 3] = [
    ("warehouse", "Get the goods ready", &["receiving", "warehouse", "freight", "dock"]),
    ("install", "Schedule the install", &["installation", "install", "crew"]),
    ("billing", "Raise the invoice", &["invoice", "billing"]),
];

fn path(root: &Config) -> PathBuf {
    desk_dir(root).join("orders.json")
}

fn owner_of(root: &Config, words: &[&str]) -> Option<String> {
    let dir = mail::directory(root);
    let by_duty = dir.iter().find(|e| e["duties"].as_array().into_iter().flatten().filter_map(|d| d.as_str()).any(|d| words.contains(&d)));
    by_duty.map(|e| s(e, "id").to_string()).or_else(|| Some(super::estimator_id(root)).filter(|e| !e.is_empty()))
}

fn qty(lines: &Value, sku: &str) -> i64 {
    lines.as_array().into_iter().flatten().find(|l| s(l, "sku") == sku).and_then(|l| l["qty"].as_i64()).unwrap_or(0)
}

fn name_of<'a>(book: &'a Value, sku: &'a str) -> &'a str {
    book["items"].as_array().into_iter().flatten().find(|i| s(i, "sku") == sku).map_or(sku, |i| s(i, "name"))
}

/// What changed since the previous version, in words ("20 more Stackable chair").
fn changes(old: &Value, new: &Value, book: &Value) -> Vec<String> {
    let skus: Vec<&str> = old["lines"].as_array().into_iter().flatten().chain(new["lines"].as_array().into_iter().flatten()).map(|l| s(l, "sku")).collect();
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for sku in skus.into_iter().filter(|k| { let fresh = !seen.contains(k); seen.push(*k); fresh }) {
        let (a, b) = (qty(&old["lines"], sku), qty(&new["lines"], sku));
        if a != b {
            out.push(format!("{} {} {}", (b - a).abs(), if b > a { "more" } else { "fewer" }, name_of(book, sku)));
        }
    }
    out
}

fn steps_for(part: &str, order: &Value, book: &Value, changed: &[String]) -> Vec<Value> {
    let mut texts: Vec<String> = Vec::new();
    if !changed.is_empty() {
        texts.push(format!("This order changed: {}.", changed.join(", ")));
    }
    let lines: Vec<&Value> = order["lines"].as_array().into_iter().flatten().collect();
    let each = |f: &dyn Fn(&Value, &Value) -> Option<String>| -> Vec<String> {
        lines.iter().filter_map(|l| f(l, book["items"].as_array().into_iter().flatten().find(|i| s(i, "sku") == s(l, "sku")).unwrap_or(&Value::Null))).collect()
    };
    match part {
        "warehouse" => {
            texts.extend(each(&|l, _| Some(format!("{} \u{d7} {}: confirm it is in stock or on order.", l["qty"], name_of(book, s(l, "sku"))))));
            texts.push(format!("Hold it for {}.", s(order, "customer")));
        }
        "install" => {
            let jobs = each(&|l, i| (i["install_cents"].as_i64().unwrap_or(0) > 0).then(|| format!("{} \u{d7} {}: needs installing.", l["qty"], name_of(book, s(l, "sku")))));
            if jobs.is_empty() {
                texts.push("Nothing here needs installing.".to_string());
            } else {
                texts.extend(jobs);
                texts.push(format!("Agree a date with {}.", if s(order, "contact").is_empty() { "the customer" } else { s(order, "contact") }));
            }
        }
        _ => {
            texts.push(format!("Invoice {} for {} (contract {}, version {}).", s(order, "customer"), super::money(order["total_cents"].as_i64().unwrap_or(0)), s(order, "contract"), order["version"]));
        }
    }
    texts.into_iter().enumerate().map(|(i, t)| json!({"id": format!("s{i}"), "text": t, "later": false})).collect()
}

/// Create the order for a signed-off contract, or revise it if one exists, and give each owner
/// their card. Returns one plain sentence for the sign-off outcome.
pub fn hand_off(root: &Config, contract_id: &str) -> String {
    let Some((contract, book)) = estimating::contract_with_book(root, contract_id) else { return "No order was started: the contract was not found.".to_string() };
    let id = format!("ORD-{contract_id}");
    let planned = with_lock(root, || -> Result<(Value, Vec<String>), String> {
        let mut all = read(&path(root), json!({}));
        let prev = all[&id].clone();
        let changed = if prev.is_null() { Vec::new() } else { changes(&prev, &contract, &book) };
        if !prev.is_null() && changed.is_empty() && prev["version"] == contract["version"] {
            return Err("This order is already with the team.".to_string());
        }
        let rev = prev["rev"].as_i64().unwrap_or(0) + 1;
        let mut order = json!({
            "id": id, "contract": contract_id, "customer": s(&contract, "customer"), "contact": s(&contract, "contact"),
            "version": contract["version"], "total_cents": contract["total_cents"], "lines": contract["lines"],
            "rev": rev, "created_ms": if prev.is_null() { json!(records::now_millis()) } else { prev["created_ms"].clone() },
            "status": "open", "parts": {},
        });
        for (part, label, words) in PARTS {
            let Some(owner) = owner_of(root, words) else { continue };
            let task = json!({"owner": owner, "label": label, "status": "waiting", "decision_id": null});
            order["parts"][part] = task;
        }
        all[&id] = order.clone();
        write(&path(root), &all)?;
        Ok((order, changed))
    });
    let (mut order, changed) = match planned {
        Ok(p) => p,
        Err(e) => return e,
    };
    let mut sent = 0;
    for (part, label, _) in PARTS {
        let owner = s(&order["parts"][part], "owner").to_string();
        if owner.is_empty() {
            continue;
        }
        let Ok(cfg) = super::estimator_cfg_for(root, &owner) else { continue };
        // A newer version replaces any card the owner has not answered yet.
        for d in records::load_decisions(&cfg.data_dir).iter().filter(|d| s(d, "kind") == TASK && s(d, "status") == "pending" && s(d, "order_id") == id && s(d, "part") == part) {
            let _ = records::resolve_decision(&cfg, s(d, "id"), false);
            let _ = records::set_decision_outcome(&cfg.data_dir, s(d, "id"), "Replaced by a newer version of this order.");
        }
        let did = records::add_decision_with(
            &cfg.data_dir,
            TASK,
            &format!("{label} for {}", s(&order, "customer")),
            None,
            "",
            json!({"title": label, "steps": steps_for(part, &order, &book, &changed), "yes": "Done", "no": "There's a problem", "order_id": id, "part": part, "rev": order["rev"]}),
        );
        order["parts"][part]["decision_id"] = json!(did);
        sent += 1;
    }
    let _ = with_lock(root, || {
        let mut all = read(&path(root), json!({}));
        all[&id] = order.clone();
        write(&path(root), &all)
    });
    format!("Order {id} went to {sent} {}.", if sent == 1 { "person" } else { "people" })
}

/// A person's answer on an order card (or the estimator's on a problem note).
pub fn settle(root: &Config, decision: &Value, approve: bool) -> Option<String> {
    match decision["kind"].as_str()? {
        NOTE => return Some("Noted.".to_string()),
        TASK => {}
        _ => return None,
    }
    let (id, part) = (s(decision, "order_id"), s(decision, "part"));
    let mut problem: Option<(String, String)> = None;
    let outcome = with_lock(root, || {
        let mut all = read(&path(root), json!({}));
        let o = &mut all[id];
        if o.is_null() || o["rev"] != decision["rev"] {
            return "This was replaced by a newer version of the order, so nothing changed.".to_string();
        }
        o["parts"][part]["status"] = json!(if approve { "done" } else { "blocked" });
        let all_done = PARTS.iter().all(|(p, _, _)| o["parts"][*p].is_null() || o["parts"][*p]["status"] == "done");
        o["status"] = json!(if all_done { "complete" } else if o["parts"].as_object().is_some_and(|m| m.values().any(|v| v["status"] == "blocked")) { "blocked" } else { "open" });
        let msg = if approve {
            if all_done { format!("Done. Order {id} is complete.") } else { "Done. Thank you.".to_string() }
        } else {
            problem = Some((s(&o["parts"][part], "label").to_string(), s(o, "customer").to_string()));
            "Marked as a problem. The estimator has been told.".to_string()
        };
        let _ = write(&path(root), &all);
        msg
    });
    if let Some((label, customer)) = problem {
        if let Ok(cfg) = super::estimator_cfg(root) {
            records::add_decision_with(&cfg.data_dir, NOTE, &format!("Problem on the order for {customer}: \"{label}\" could not be done."), None, "", json!({"title": "Order problem", "yes": "Got it", "no": "Later", "order_id": id}));
        }
    }
    Some(outcome)
}

pub fn list(root: &Config) -> Value {
    let all = read(&path(root), json!({}));
    let mut v: Vec<Value> = all.as_object().map(|m| m.values().cloned().collect()).unwrap_or_default();
    v.sort_by_key(|o| std::cmp::Reverse(o["created_ms"].as_u64().unwrap_or(0)));
    json!({"orders": v})
}
