//! Real incoming mail for the office desk. When an admin turns it on, each
//! person's connected Outlook inbox is checked for new messages, and every new
//! one goes through the same routing as `POST /api/desk/inbound`. It only reads:
//! mail is never marked read, moved or deleted, and nothing is sent. Replies to
//! customers wait for approval unless an admin chose auto-send.

use super::{desk_dir, inbound, read, s, with_lock, write, Mail};
use crate::{plugin_cloud, Config, Person};
use serde_json::{json, Value};
use std::path::PathBuf;

fn path(root: &Config) -> PathBuf {
    desk_dir(root).join("inbox.json")
}

pub fn status(root: &Config) -> Value {
    let st = read(&path(root), json!({}));
    json!({"enabled": st["enabled"] == true, "checked_ms": st["checked_ms"]})
}

pub fn set_enabled(root: &Config, on: bool) -> Result<Value, String> {
    with_lock(root, || {
        let mut st = read(&path(root), json!({}));
        st["enabled"] = json!(on);
        write(&path(root), &st).map(|_| status(root))
    })
}

fn sender(m: &Value) -> &str {
    m["from"]["emailAddress"]["address"].as_str().unwrap_or("")
}

/// One person's inbox. The first look only notes where the inbox stands, so
/// old mail is never pulled in; after that each new message is routed once.
fn poll_person(root: &Config, person: &Person, st: &mut Value) -> Result<Vec<Value>, String> {
    let cfg = root.person_config(person);
    let mine = &mut st["people"][person.id.as_str()];
    let first = mine["init"] != true;
    let cursor = s(mine, "cursor").to_string();
    let q = if first {
        "/me/mailFolders/inbox/messages?$top=1&$orderby=receivedDateTime%20desc&$select=id,receivedDateTime".to_string()
    } else {
        let filter = if cursor.is_empty() { String::new() } else { format!("&$filter=receivedDateTime%20ge%20{cursor}") };
        format!("/me/mailFolders/inbox/messages?$top=25&$orderby=receivedDateTime%20asc{filter}&$select=id,subject,from,replyTo,hasAttachments,receivedDateTime,body,isDraft")
    };
    let Some((page, account)) = plugin_cloud::graph_get(&cfg, &q)? else {
        return Ok(vec![]);
    };
    let msgs = page["value"].as_array().cloned().unwrap_or_default();
    if first {
        mine["init"] = json!(true);
        mine["cursor"] = json!(msgs.first().map_or("", |m| s(m, "receivedDateTime")));
        mine["seen"] = json!(msgs.iter().map(|m| s(m, "id")).collect::<Vec<_>>());
        return Ok(vec![]);
    }
    if account.is_empty() {
        return Err("this Microsoft account has no mail address to route by".to_string());
    }
    let mut seen: Vec<Value> = mine["seen"].as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for m in msgs.iter().filter(|m| m["isDraft"] != true) {
        let id = s(m, "id");
        if seen.iter().any(|x| x == id) || sender(m).eq_ignore_ascii_case(&account) {
            continue;
        }
        let mail = Mail { from: sender(m).to_string(), to: account.clone(), subject: s(m, "subject").to_string(), body: s(&m["body"], "content").to_string() };
        let reply_to: Vec<String> = m["replyTo"].as_array().into_iter().flatten().filter_map(|r| r["emailAddress"]["address"].as_str().map(str::to_string)).collect();
        let msg = crate::phish::Msg {
            from_name: s(&m["from"]["emailAddress"], "name"),
            from_addr: &mail.from,
            reply_to: &reply_to,
            subject: &mail.subject,
            body: &mail.body,
            has_attachments: m["hasAttachments"] == true,
        };
        // A message that looks fake is held for the person's yes or no: not routed, drafted or answered.
        if let Some(reasons) = crate::it_duties::screen_mail(root, &cfg.data_dir, &msg, &mail) {
            out.push(json!({"kind": "held", "subject": mail.subject, "reasons": reasons}));
            seen.push(json!(id));
            mine["cursor"] = json!(s(m, "receivedDateTime"));
            continue;
        }
        out.push(match inbound(root, &mail) {
            Ok(v) => v,
            Err(e) => json!({"kind": "error", "error": e, "subject": mail.subject}),
        });
        seen.push(json!(id));
        mine["cursor"] = json!(s(m, "receivedDateTime"));
    }
    let keep = seen.len().saturating_sub(200);
    mine["seen"] = json!(seen.split_off(keep));
    Ok(out)
}

/// Check every person's connected inbox once. Returns what was routed.
pub fn poll(root: &Config, people: &[Person]) -> Result<Vec<Value>, String> {
    if status(root)["enabled"] != true {
        return Err("inbox routing is off".to_string());
    }
    let mut st = read(&path(root), json!({}));
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for p in people {
        match poll_person(root, p, &mut st) {
            Ok(v) => out.extend(v),
            Err(e) => errors.push(format!("{}: {e}", p.name)),
        }
    }
    st["checked_ms"] = json!(crate::records::now_millis());
    with_lock(root, || {
        // Keep an admin's on/off choice made while this check was running.
        let enabled = read(&path(root), json!({}))["enabled"].clone();
        st["enabled"] = enabled;
        write(&path(root), &st)
    })?;
    if out.is_empty() && !errors.is_empty() {
        return Err(errors.join("; "));
    }
    Ok(out)
}
