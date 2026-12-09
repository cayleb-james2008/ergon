//! Company-wide mail classification & log, routing handoffs through `agent_handoff`.
//! When a message lands with the wrong person, `mail::route` identifies who
//! owns the work (duties and names in the directory) and hands it over via
//! `crate::agent_handoff::route_mail_handoff` (one unified handoff/routing
//! mechanism, `docs/SINGLE-WAY.md`). People see only what they need: the owner
//! and the original recipient see the message, a person whose duties it touches
//! sees a one-line heads-up, and everyone else sees nothing. Admins can audit
//! the full log.

use super::{desk_dir, read, s, with_lock, write, Mail};
use crate::{records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;

fn dir_path(root: &Config) -> PathBuf {
    desk_dir(root).join("directory.json")
}
fn log_path(root: &Config) -> PathBuf {
    desk_dir(root).join("mail.json")
}

pub fn directory(root: &Config) -> Vec<Value> {
    read(&dir_path(root), json!([])).as_array().cloned().unwrap_or_default()
}

pub fn set_directory(root: &Config, employees: &Value) -> Result<(), String> {
    if !employees.is_array() {
        return Err("directory must be a list of employees".to_string());
    }
    write(&dir_path(root), employees)
}

/// Set what one person handles: their area and the words that mark mail as theirs.
pub fn set_handles(root: &Config, id: &str, area: &str, duties: &str) -> Result<Value, String> {
    with_lock(root, || {
        let mut dir = directory(root);
        let e = dir.iter_mut().find(|e| s(e, "id") == id).ok_or("that person is not in the company mail directory yet")?;
        e["area"] = json!(area.trim());
        let words: Vec<String> = duties.split([',', '\n']).map(|d| d.trim().to_lowercase()).filter(|d| !d.is_empty()).collect();
        e["duties"] = json!(words);
        let out = e.clone();
        set_directory(root, &Value::Array(dir)).map(|_| out)
    })
}

fn has_phrase(text: &str, phrase: &str) -> bool {
    let p = phrase.to_lowercase();
    text.match_indices(&p).any(|(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + p.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric()) && !after.is_some_and(|c| c.is_alphanumeric() && c != 's')
    })
}

/// Names count only when someone is being addressed ("Hi Sasha", "ask Sasha",
/// "Sasha, can you..."), never in a sign-off like "Thanks, Joe".
fn addressed(text: &str, first: &str) -> bool {
    let f = first.to_lowercase();
    let t = text.to_lowercase();
    let words: Vec<&str> = t.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).collect();
    let lead = ["hi", "hello", "hey", "dear", "for", "ask", "tell", "attn", "attention", "to"];
    words.first() == Some(&f.as_str()) || words.windows(2).any(|w| w[1] == f && lead.contains(&w[0]))
}

fn score(emp: &Value, subject: &str, body: &str, is_recipient: bool) -> (i64, Vec<String>) {
    let (subject, body) = (subject.to_lowercase(), body.to_lowercase());
    let mut total = 0;
    let mut matched = Vec::new();
    for d in emp["duties"].as_array().into_iter().flatten().filter_map(|d| d.as_str()) {
        let w = if has_phrase(&subject, d) { 3 } else if has_phrase(&body, d) { 1 } else { 0 };
        if w > 0 {
            total += w;
            matched.push(d.to_string());
        }
    }
    let first = s(emp, "name").split_whitespace().next().unwrap_or("");
    if !is_recipient && !first.is_empty() && (addressed(&subject, first) || addressed(&body, first)) {
        total += 4;
        matched.push(format!("addressed to {first}"));
    }
    (total, matched)
}

/// The number after the highest one used, so an id is never handed out twice once old entries are deleted.
fn next_id(log: &[Value]) -> u64 {
    log.iter().filter_map(|e| s(e, "id").strip_prefix("M-")?.parse::<u64>().ok()).max().unwrap_or(0) + 1
}

/// Deletes routed-mail copies older than `cutoff_ms` (or with `dry`, only counts them).
pub fn expire(root: &Config, cutoff_ms: u64, dry: bool) -> usize {
    with_lock(root, || {
        let log = read(&log_path(root), json!([])).as_array().cloned().unwrap_or_default();
        let old = |e: &Value| e["ts"].as_u64().is_some_and(|t| t > 0 && t < cutoff_ms);
        let gone = log.iter().filter(|e| old(e)).count();
        let kept: Vec<Value> = log.into_iter().filter(|e| !old(e)).collect();
        if gone > 0 && !dry && write(&log_path(root), &json!(kept)).is_err() {
            return 0;
        }
        gone
    })
}

/// Decide who owns `mail` and record it in the shared log. `hops` > 0 means the
/// message was already routed once and stays where it is (no ping-pong).
pub fn route(root: &Config, mail: &Mail, hops: i64) -> Result<Value, String> {
    let dir = directory(root);
    if dir.is_empty() {
        return Err("no employee directory yet".to_string());
    }
    let recipient = dir.iter().find(|e| s(e, "email").eq_ignore_ascii_case(&mail.to));
    let scored: Vec<(&Value, i64, Vec<String>)> = dir.iter().map(|e| { let (n, m) = score(e, &mail.subject, &mail.body, s(e, "email").eq_ignore_ascii_case(&mail.to)); (e, n, m) }).collect();
    let rscore = recipient.and_then(|r| scored.iter().find(|x| s(x.0, "id") == s(r, "id")).map(|x| x.1)).unwrap_or(0);
    let mut ranked: Vec<&(&Value, i64, Vec<String>)> = scored.iter().filter(|x| x.1 > 0).collect();
    ranked.sort_by_key(|x| std::cmp::Reverse(x.1));
    let best = ranked.first().copied();
    let second = ranked.get(1).map_or(0, |x| x.1);
    let (owner, action, reason, matched, unsure) = match (recipient, best) {
        (Some(r), Some(b)) if s(b.0, "id") != s(r, "id") && hops == 0 && b.1 >= 3 && b.1 - rscore >= 2 && b.1 > second => {
            let area = if s(b.0, "area").is_empty() { "This" } else { s(b.0, "area") };
            (Some(b.0), "routed", format!("{area} is {}'s job, so {}'s agent handed it over.", s(b.0, "name"), s(r, "name")), b.2.clone(), false)
        }
        (Some(r), Some(b)) => {
            let doubt = s(b.0, "id") != s(r, "id") && b.1 > rscore && hops == 0;
            let msg = if doubt { format!("Someone else may own this, but it was not clear enough to move. Left with {}.", s(r, "name")) } else { format!("This is {}'s to handle.", s(r, "name")) };
            (Some(r), "kept", msg, b.2.clone(), doubt)
        }
        (Some(r), None) => (Some(r), "kept", format!("Nothing here points elsewhere. Left with {}.", s(r, "name")), vec![], false),
        (None, Some(b)) => (Some(b.0), "routed", format!("Sent to an address nobody uses here, so it went to {}, who owns this.", s(b.0, "name")), b.2.clone(), false),
        (None, None) => (None, "unowned", "No one in the directory matches this message.".to_string(), vec![], true),
    };
    let owner_id = owner.map(|o| s(o, "id").to_string());
    let rid = recipient.map(|r| s(r, "id").to_string());
    let fyi: Vec<String> = scored
        .iter()
        .filter(|(e, n, _)| *n >= 3 && Some(s(e, "id")) != owner_id.as_deref() && Some(s(e, "id")) != rid.as_deref())
        .take(2)
        .map(|(e, _, _)| s(e, "id").to_string())
        .collect();
    with_lock(root, || {
        let mut log = read(&log_path(root), json!([])).as_array().cloned().unwrap_or_default();
        let mail_id = format!("M-{:04}", next_id(&log));
        let handoff_id = crate::agent_handoff::route_mail_handoff(
            root,
            &mail_id,
            &mail.from,
            &mail.to,
            &mail.subject,
            rid.as_deref(),
            owner_id.as_deref(),
            action,
            &reason,
            &matched,
            &fyi,
            hops,
        )?;
        let e = json!({
            "id": mail_id, "ts": records::now_millis(),
            "from": mail.from, "to": mail.to, "subject": mail.subject, "body": mail.body,
            "recipient": rid, "owner": owner_id, "action": action, "reason": reason,
            "matched": matched, "fyi": fyi, "unsure": unsure, "hops": if action == "routed" { hops + 1 } else { hops },
            "handoff_id": handoff_id,
            "scores": scored.iter().filter(|x| x.1 > 0).map(|(e, n, _)| (s(e, "id").to_string(), json!(n))).collect::<serde_json::Map<_, _>>(),
        });
        log.push(e.clone());
        write(&log_path(root), &json!(log)).map(|_| e)
    })
}

/// Hand every message `from` owns to `to`, remembering where it came from. Returns the ids moved.
pub fn reassign_owner(root: &Config, from: &str, to: &str) -> Result<Vec<String>, String> {
    with_lock(root, || {
        let mut log = read(&log_path(root), json!([])).as_array().cloned().unwrap_or_default();
        let mut moved = Vec::new();
        for e in log.iter_mut().filter(|e| s(e, "owner") == from) {
            e["previous_owner"] = json!(from);
            e["owner"] = json!(to);
            moved.push(s(e, "id").to_string());
        }
        if !moved.is_empty() {
            write(&log_path(root), &json!(log))?;
        }
        Ok(moved)
    })
}

/// Undo `reassign_owner` for the messages that are still where it put them.
pub fn restore_owner(root: &Config, ids: &[String], from: &str, to: &str) -> Result<usize, String> {
    with_lock(root, || {
        let mut log = read(&log_path(root), json!([])).as_array().cloned().unwrap_or_default();
        let mut back = 0;
        for e in log.iter_mut().filter(|e| ids.iter().any(|i| i == s(e, "id")) && s(e, "owner") == to && s(e, "previous_owner") == from) {
            e["owner"] = json!(from);
            e["previous_owner"] = Value::Null;
            back += 1;
        }
        if back > 0 {
            write(&log_path(root), &json!(log))?;
        }
        Ok(back)
    })
}

/// What `person_id` may see. `admin` sees the whole log (audit).
pub fn view_for(root: &Config, person_id: &str, admin: bool) -> Vec<Value> {
    let log = read(&log_path(root), json!([]));
    let mut out = Vec::new();
    for e in log.as_array().into_iter().flatten() {
        let owner = s(e, "owner") == person_id;
        let mine = owner || s(e, "recipient") == person_id;
        let heads_up = e["fyi"].as_array().is_some_and(|f| f.iter().any(|x| x == person_id));
        if admin || mine {
            let mut v = e.clone();
            v["access"] = json!(if owner { "owner" } else if mine { "handed over" } else { "audit" });
            out.push(v);
        } else if heads_up {
            out.push(json!({"id": e["id"], "ts": e["ts"], "subject": e["subject"], "owner": e["owner"], "action": e["action"], "access": "heads-up",
                "reason": format!("Heads-up only: {} handles this. The message itself is not shared with you.", s(e, "owner"))}));
        }
    }
    out
}

pub fn seed_demo(root: &Config) -> Result<(), String> {
    set_directory(root, &json!([
        {"id": "joe-marino", "name": "Joe Marino", "role": "Account Executive", "email": "joe@demo-furnishings.example", "area": "New business and customer relationships", "duties": ["new project", "bid", "bid opening", "rfp", "site visit", "proposal", "introduction", "referral"]},
        {"id": "sasha-petrov", "name": "Sasha Petrov", "role": "Installation Coordinator", "email": "sasha@demo-furnishings.example", "area": "Installation scheduling", "duties": ["install", "installation", "crew", "installers", "site access", "punch list", "delivery window", "move-in", "elevator"]},
        {"id": "dana-whitfield", "name": "Dana Whitfield", "role": "Estimator", "email": "dana@demo-furnishings.example", "area": "Estimating and contracts", "duties": ["estimate", "quote", "pricing", "change order", "change request", "contract", "price", "how much", "cost"]},
        {"id": "marcus-bell", "name": "Marcus Bell", "role": "Warehouse Lead", "email": "marcus@demo-furnishings.example", "area": "Receiving and warehouse", "duties": ["freight", "pallet", "pallets", "shipment", "receiving", "damaged", "bill of lading", "dock", "warehouse"]},
        {"id": "lena-ortiz", "name": "Lena Ortiz", "role": "Billing", "email": "lena@demo-furnishings.example", "area": "Invoices and payments", "duties": ["invoice", "payment", "remittance", "purchase order", "w-9", "net 30", "past due", "billing"]}
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_id_never_repeats_one_after_old_entries_are_deleted() {
        assert_eq!(next_id(&[]), 1);
        assert_eq!(next_id(&[json!({"id": "M-0002"}), json!({"id": "M-0007"}), json!({"id": "odd"})]), 8, "the entries before it were deleted, the count is not the id");
    }
}
