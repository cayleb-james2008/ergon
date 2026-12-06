//! Mail history from a person's own connected Microsoft 365 mailbox (read-only Graph),
//! one row per message, so agents know what customers and vendors were told before.

use crate::import::{Row, Table};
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
    let since = def["since_days"].as_u64().filter(|d| *d > 0).map(|d| {
        let t = crate::records::now_millis().saturating_sub(d * 86_400_000);
        format!("&$filter=receivedDateTime%20ge%20{}T00:00:00Z", crate::records::date_string(t))
    }).unwrap_or_default();
    // shortcut: bodyPreview is the first 255 characters; fetch full bodies if that proves too little.
    Ok(format!("{folder}?$top=100&$orderby=receivedDateTime%20desc{since}&$select=from,toRecipients,receivedDateTime,subject,bodyPreview,isDraft"))
}

fn names(list: &Value) -> String {
    list.as_array().into_iter().flatten().filter_map(|r| r["emailAddress"]["address"].as_str()).collect::<Vec<_>>().join("; ")
}

/// The person's own mailbox, newest first, one page at a time. Drafts are skipped.
pub fn outlook(root: &Path, def: &Value) -> Result<Table, String> {
    let cfg = person_config(root, def["person"].as_str().ok_or("whose mailbox?")?);
    let mut next = Some(first_page(def)?);
    let mut buf = VecDeque::<Row>::new();
    let rows = std::iter::from_fn(move || loop {
        if let Some(r) = buf.pop_front() { return Some(r); }
        let path = next.take()?;
        match plugin_cloud::graph_get(&cfg, &path) {
            Err(e) => return Some(Err(e)),
            Ok(None) => return Some(Err("Microsoft 365 is not connected for that person. Sign in on the Connections page first".into())),
            Ok(Some((page, _))) => {
                next = page["@odata.nextLink"].as_str().map(String::from);
                for m in page["value"].as_array().into_iter().flatten().filter(|m| m["isDraft"] != true) {
                    buf.push_back(Ok(vec![
                        m["from"]["emailAddress"]["address"].as_str().unwrap_or("").to_string(), names(&m["toRecipients"]),
                        m["receivedDateTime"].as_str().unwrap_or("").to_string(), m["subject"].as_str().unwrap_or("").to_string(),
                        m["bodyPreview"].as_str().unwrap_or("").to_string(),
                    ]));
                }
            }
        }
    });
    Ok(Table { columns: ["from", "to", "date", "subject", "body"].map(String::from).to_vec(), rows: Box::new(rows) })
}

/// Proves the mailbox can be read, without pulling it.
pub fn check(root: &Path, def: &Value) -> Result<(), String> {
    first_page(def)?;
    let cfg = person_config(root, def["person"].as_str().ok_or("whose mailbox?")?);
    plugin_cloud::graph_get(&cfg, "/me/messages?$top=1&$select=id")?
        .map(drop).ok_or_else(|| "Microsoft 365 is not connected for that person. Sign in on the Connections page first".to_string())
}
