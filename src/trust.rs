//! Approvals that shrink as trust builds, for two narrow things: a plain email from the agent to one
//! person you have already said yes to, five times in a row, and a plain row for one web app's route
//! (see `approval_groups`), five yeses in a row, where rows answered together count as one yes.
//! Ergon then asks once whether to stop asking. Everything else always asks: money, attachments,
//! several or new recipients, deletes, access changes, and any workspace set to strict or air-gapped.
//! A no or an edit starts over, each message sent this way is listed, and one tap turns it off.
//!
//! State is `trust.json` in the person's data folder, outside the agent's workspace.

use crate::records;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Mutex;

pub const OFFER: &str = "trust_offer";
const ENOUGH: u64 = 5;
/// The most messages one rule sends in a day before it asks again; a rule for a web app's rows allows a working day's worth.
const PER_DAY: usize = 10;
const ROWS_PER_DAY: usize = 100;
/// Rows answered within this long of a counted yes are the same yes: a group of rows is answered with one tap.
const SAME_TAP_MS: u64 = 600_000;
const KEEP: usize = 200;
const MONEY: &[&str] = &["usd", "invoice", "payment", "gift card", "venmo", "paypal", "crypto", "iban", "routing", "account", "price", "quote", "refund", "bank", "wire", "transfer", "deposit", "payroll", "salary", "contract", "password"];

static LOCK: Mutex<()> = Mutex::new(());

fn off_flag(data_dir: &Path) -> std::path::PathBuf {
    records::infer_root_data_dir(data_dir).join("auto_approve_off")
}

/// The administrator's switch, for the whole company.
pub fn enabled(data_dir: &Path) -> bool {
    !off_flag(data_dir).exists()
}

pub fn set_enabled(data_dir: &Path, on: bool) -> Result<(), String> {
    let path = off_flag(data_dir);
    let done = if on { std::fs::remove_file(path) } else { std::fs::write(path, "off\n") };
    match done {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

fn load(data_dir: &Path) -> Value {
    std::fs::read_to_string(data_dir.join("trust.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| json!({"rules": {}, "sent": []}))
}

fn edit<T>(data_dir: &Path, f: impl FnOnce(&mut Value) -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut state = load(data_dir);
    let out = f(&mut state);
    if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
        let _ = crate::tools::atomic_write_bytes_with_mode(&data_dir.join("trust.json"), &bytes, Some(0o600));
    }
    out
}

/// Whether lowercase text mentions money, an account or a contract. A number alone is not asked about here.
pub(crate) fn money_words(text: &str) -> bool {
    text.chars().any(|c| "$€£¥₹₿".contains(c)) || text.split(|c: char| !c.is_alphabetic()).any(|w| w == "pay") || MONEY.iter().any(|w| text.contains(w))
}

/// What a message would be trusted under, or `None` when it must always be asked about.
pub fn key(connector_id: &str, payload: &Value, has_attachment: bool) -> Option<String> {
    let to = match &payload["to"] {
        Value::String(s) => s.trim(),
        Value::Array(a) if a.len() == 1 => a[0].as_str()?.trim(),
        _ => return None,
    }
    .to_ascii_lowercase();
    let fields = payload.as_object()?;
    // `_thread` and `_defer_decision` are Ergon's own; any other field could be mailed unread.
    let plain = fields.keys().all(|k| matches!(k.as_str(), "_thread" | "_defer_decision") || matches!(k.as_str(), "to" | "subject" | "body" | "text" | "message"));
    if has_attachment || !plain || to.matches('@').count() != 1 || to.contains([',', ';', ' ', '<']) {
        return None;
    }
    let words: String = ["subject", "body", "text", "message"]
        .iter()
        .filter_map(|k| fields.get(*k))
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string) + " ")
        .collect::<String>()
        .to_lowercase();
    // Any number could be an amount or an account, so it asks.
    let money = words.chars().any(char::is_numeric) || money_words(&words);
    (!money).then(|| format!("{connector_id}:{to}"))
}

/// What a plain row for a web app's route would be trusted under, or `None` when it must always be asked about.
pub fn row_key(connector_id: &str, connector_name: &str, payload: &Value) -> Option<String> {
    crate::approval_groups::plain_row(connector_id, connector_name, payload).map(|app| format!("{connector_id}:{app}"))
}

fn is_rows(key: &str) -> bool {
    key.starts_with(crate::connectors::ROUTE_PREFIX)
}

/// Whether this message may go without asking. If so it is written to the list first.
pub fn take(data_dir: &Path, key: &str, summary: &str) -> bool {
    if !enabled(data_dir) {
        return false;
    }
    let now = records::now_millis();
    edit(data_dir, |state| {
        if state["rules"][key]["on"] != true {
            return false;
        }
        let Some(sent) = state["sent"].as_array_mut() else { return false };
        let cap = if is_rows(key) { ROWS_PER_DAY } else { PER_DAY };
        if sent.iter().filter(|e| e["key"] == key && now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) < 86_400_000).count() >= cap {
            return false;
        }
        sent.push(json!({"ts": now, "key": key, "summary": summary}));
        let extra = sent.len().saturating_sub(KEEP);
        sent.drain(..extra);
        true
    })
}

/// Learns from one settled card. Called for every yes and no, from wherever it was given.
pub fn note(data_dir: &Path, decision: &Value, approved: bool) {
    // A no, or a changed message, starts over for that person, whether or not that card could have counted.
    if decision["kind"] != OFFER && (!approved || decision["edited"] == true) {
        forget_route(data_dir, decision);
        return forget_recipients(data_dir, decision);
    }
    let Some(key) = decision["trust_key"].as_str() else { return };
    if decision["kind"] == OFFER {
        // Asked once: a no here keeps the count from asking again.
        if approved {
            edit(data_dir, |state| state["rules"][key]["on"] = json!(true));
        }
        return;
    }
    let ask = edit(data_dir, |state| {
        let now = records::now_millis();
        let rule = &mut state["rules"][key];
        let same_tap = is_rows(key) && now.saturating_sub(rule["at"].as_u64().unwrap_or(0)) < SAME_TAP_MS;
        if !same_tap {
            rule["yes"] = json!(rule["yes"].as_u64().unwrap_or(0) + 1);
            rule["at"] = json!(now);
        }
        let ask = rule["yes"].as_u64().unwrap_or(0) >= ENOUGH && rule["asked"] != true && rule["on"] != true && enabled(data_dir);
        if ask {
            rule["asked"] = json!(true);
        }
        ask
    });
    if ask {
        let to = key.split_once(':').map_or(key, |(_, to)| to);
        let said = if is_rows(key) {
            format!("You have said yes to rows for {to} {ENOUGH} times in a row. Plain rows like these could go in without asking. A row that looks like money, mail or a person's address would still ask.")
        } else {
            format!("You have said yes to {ENOUGH} emails to {to} in a row. Plain emails to them could go without asking. Anything about money, with a number in it, or with a file would still ask.")
        };
        records::add_decision_with(
            data_dir,
            OFFER,
            &said,
            None,
            "",
            json!({"trust_key": key, "title": "Do this automatically from now on?", "yes": "Yes", "no": "Keep asking me"}),
        );
    }
}

/// Starts over for one kind of message: after a no, an edit, or a tap on "ask me again".
pub fn forget(data_dir: &Path, key: &str) {
    edit(data_dir, |state| {
        if let Some(rules) = state["rules"].as_object_mut() {
            rules.remove(key);
        }
    });
    // A question still waiting about it goes too.
    for d in records::load_decisions(data_dir).iter().filter(|d| d["kind"] == OFFER && d["status"] == "pending" && d["trust_key"] == key) {
        records::expire_decision(data_dir, d["id"].as_str().unwrap_or(""), "Not needed any more.");
    }
}

/// Starts over for everyone a mail card was addressed to.
pub fn forget_recipients(data_dir: &Path, decision: &Value) {
    let to = match decision["kind"].as_str() {
        Some("connector_delivery") => &decision["payload"]["to"],
        Some("plugin_action") => &decision["args"]["to"],
        _ => return,
    };
    let to = to.to_string().to_ascii_lowercase();
    let keys: Vec<String> = load(data_dir)["rules"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| k.split_once(':').is_some_and(|(_, who)| to.contains(who)))
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        forget(data_dir, &key);
    }
}

/// Starts over for the web app a row card was for.
fn forget_route(data_dir: &Path, decision: &Value) {
    let Some(id) = decision["connector_id"].as_str().filter(|id| is_rows(id)) else { return };
    let keys: Vec<String> = load(data_dir)["rules"].as_object().into_iter().flatten().filter(|(k, _)| k.starts_with(&format!("{id}:"))).map(|(k, _)| k.clone()).collect();
    for key in keys {
        forget(data_dir, &key);
    }
}

/// What the person can see: who goes without asking, and what was sent that way, newest first.
pub fn status(data_dir: &Path) -> Value {
    let state = load(data_dir);
    let rules: Vec<Value> = state["rules"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, r)| r["on"] == true)
        .map(|(k, _)| {
            let to = k.split_once(':').map_or(k.as_str(), |(_, to)| to);
            json!({"key": k, "to": if is_rows(k) { format!("Rows for {to}") } else { to.to_string() }})
        })
        .collect();
    let sent: Vec<Value> = state["sent"].as_array().into_iter().flatten().rev().take(20).cloned().collect();
    json!({"enabled": enabled(data_dir), "rules": rules, "sent": sent})
}
