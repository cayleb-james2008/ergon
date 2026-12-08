//! Mail history from a person's own connected Microsoft 365 mailbox (read-only Graph),
//! one row per message, so agents know what customers and vendors were told before.

use crate::import::Table;
use crate::{plugin_cloud, Config, Person};
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;

pub(crate) fn person_config(root: &Path, person: &str) -> Config {
    let root_cfg = Config { data_dir: root.to_path_buf(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"),
        model_base_url: String::new(), model_id: String::new(), api_key: None };
    if person == "default" { return root_cfg; }
    root_cfg.person_config(&Person { id: person.to_string(), name: person.to_string(), role: String::new() })
}

fn first_page(def: &Value) -> Result<String, String> {
    let folder = match def["folder"].as_str().unwrap_or("inbox") {
        f @ ("inbox" | "sentitems" | "archive") => format!("/me/mailFolders/{f}/messages"),
        "all" => "/me/messages".to_string(),
        f => return Err(format!("unknown folder '{f}': use inbox, sentitems, archive or all")),
    };
    // After the first run only mail since the last good run is asked for (a day back, since rows merge by id).
    let back = match def["last_ok_ms"].as_u64() {
        Some(t) => Some(t.saturating_sub(86_400_000)),
        None => def["since_days"].as_u64().filter(|d| *d > 0).map(|d| crate::records::now_millis().saturating_sub(d * 86_400_000)),
    };
    let since = back.map(|t| format!("&$filter=receivedDateTime%20ge%20{}T00:00:00Z", crate::records::date_string(t))).unwrap_or_default();
    // uniqueBody is the text this message adds, without the quoted thread under it.
    Ok(format!("{folder}?$top=50&$orderby=receivedDateTime%20desc{since}&$select=id,from,toRecipients,ccRecipients,receivedDateTime,subject,uniqueBody,bodyPreview,hasAttachments,isDraft"))
}

fn names(list: &Value) -> String {
    list.as_array().into_iter().flatten().filter_map(|r| r["emailAddress"]["address"].as_str()).collect::<Vec<_>>().join("; ")
}

/// Reads a Graph list one page at a time (read-only), turning each item into a row; a draft or an item `row` skips is left out.
fn graph_rows(cfg: Config, first: String, row: fn(&Value) -> Option<Vec<String>>) -> Box<dyn Iterator<Item = Result<Vec<String>, String>>> {
    let (mut next, mut buf) = (Some(first), VecDeque::<Vec<String>>::new());
    Box::new(std::iter::from_fn(move || loop {
        if let Some(r) = buf.pop_front() { return Some(Ok(r)); }
        let path = next.take()?;
        match plugin_cloud::graph_get(&cfg, &path) {
            Err(e) => return Some(Err(e)),
            Ok(None) => return Some(Err("Microsoft 365 is not connected for that person. Sign in on the Connections page first".into())),
            Ok(Some((page, _))) => {
                next = page["@odata.nextLink"].as_str().map(String::from);
                buf.extend(page["value"].as_array().into_iter().flatten().filter_map(row));
            }
        }
    }))
}

fn message_row(m: &Value) -> Option<Vec<String>> {
    if m["isDraft"] == true { return None; }
    let s = |k: &str| m[k].as_str().unwrap_or("").to_string();
    let text = m["uniqueBody"]["content"].as_str().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| m["bodyPreview"].as_str().unwrap_or(""));
    Some(vec![
        s("id"), m["from"]["emailAddress"]["address"].as_str().unwrap_or("").to_string(), names(&m["toRecipients"]), names(&m["ccRecipients"]),
        s("receivedDateTime"), s("subject"), text.trim().to_string(), if m["hasAttachments"] == true { "yes" } else { "no" }.into(),
        m["from"]["emailAddress"]["name"].as_str().unwrap_or("").to_string(),
    ])
}

/// The person's own mailbox, newest first, one page at a time. Drafts are skipped.
pub fn outlook(root: &Path, def: &Value) -> Result<Table, String> {
    let cfg = person_config(root, def["person"].as_str().ok_or("whose mailbox?")?);
    let columns = ["id", "from", "to", "cc", "date", "subject", "body", "attachments", "from_name"].map(String::from).to_vec();
    Ok(Table { columns, rows: graph_rows(cfg, first_page(def)?, message_row) })
}

/// "weekly on friday", "daily (every 2)": the repeat pattern of a calendar series, in words.
fn repeats(r: &Value) -> String {
    let p = &r["pattern"];
    let Some(kind) = p["type"].as_str() else { return String::new() };
    let days = p["daysOfWeek"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    let every = p["interval"].as_u64().filter(|n| *n > 1).map(|n| format!(" (every {n})")).unwrap_or_default();
    format!("{}{every}{}", kind.trim_start_matches("absolute").trim_start_matches("relative").to_lowercase(), if days.is_empty() { String::new() } else { format!(" on {days}") })
}

fn event_row(e: &Value) -> Option<Vec<String>> {
    let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
    let who = |a: &Value| format!("{} <{}>", a["emailAddress"]["name"].as_str().unwrap_or(""), a["emailAddress"]["address"].as_str().unwrap_or(""));
    Some(vec![
        s("id"), s("subject"), e["start"]["dateTime"].as_str().unwrap_or("").to_string(), who(&e["organizer"]),
        e["attendees"].as_array().into_iter().flatten().map(who).collect::<Vec<_>>().join("; "),
        repeats(&e["recurrence"]), e["location"]["displayName"].as_str().unwrap_or("").to_string(), s("bodyPreview"),
    ])
}

/// The person's own calendar, read-only: single events and the series (with how they repeat).
pub fn calendar(root: &Path, def: &Value) -> Result<Table, String> {
    let cfg = person_config(root, def["person"].as_str().ok_or("whose calendar?")?);
    let back = def["since_days"].as_u64().filter(|d| *d > 0).map(|d| format!("&$filter=start/dateTime%20ge%20'{}T00:00:00Z'", crate::records::date_string(crate::records::now_millis().saturating_sub(d * 86_400_000)))).unwrap_or_default();
    let first = format!("/me/events?$top=50&$orderby=start/dateTime%20desc{back}&$select=id,subject,organizer,attendees,start,recurrence,location,bodyPreview");
    let columns = ["id", "subject", "start", "organizer", "attendees", "recurrence", "location", "description"].map(String::from).to_vec();
    Ok(Table { columns, rows: graph_rows(cfg, first, event_row) })
}

/// Proves the mailbox can be read, without pulling it.
pub fn check(root: &Path, def: &Value) -> Result<(), String> {
    if def["kind"] != "outlook_calendar" { first_page(def)?; }
    let cfg = person_config(root, def["person"].as_str().ok_or("whose mailbox?")?);
    let probe = if def["kind"] == "outlook_calendar" { "/me/events?$top=1&$select=id" } else { "/me/messages?$top=1&$select=id" };
    plugin_cloud::graph_get(&cfg, probe)?
        .map(drop).ok_or_else(|| "Microsoft 365 is not connected for that person. Sign in on the Connections page first".to_string())
}
