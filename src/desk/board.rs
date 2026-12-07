//! The warehouse board: production lines A to S, each holding jobs. People watch it as a company app
//! (Library, "Warehouse board"); agents read and change the same data with the `board` tool, so a change
//! by either shows up for the other. Sample data until the real jobs are connected.

use super::{desk_dir, read, s, with_lock, write};
use crate::{records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static SEQ: AtomicU64 = AtomicU64::new(0);

pub const PAGE: &str = include_str!("board.html");
const LINES: &str = "ABCDEFGHIJKLMNOPQRS";
const STATUSES: [&str; 4] = ["open", "hold", "ready", "done"];

fn path(root: &Config) -> PathBuf {
    desk_dir(root).join("board.json")
}

/// Made-up jobs, so the board is never empty on day one. Replaced by whatever people and agents save.
fn sample() -> Value {
    let rows = [
        ("A", "Harbor Dental, 14 workstations", "Panels short by 2", "open"),
        ("A", "Riverside Library, 40 chairs", "", "ready"),
        ("B", "Maple Street School, 22 desks", "Delivery Friday", "open"),
        ("C", "Northgate Clinic, waiting room", "Fabric on hold", "hold"),
        ("D", "Union Hall, 120 stackable chairs", "", "open"),
        ("F", "City Credit Union, teller line", "Install crew booked", "ready"),
        ("H", "Pine Ridge Offices, 3rd floor", "", "open"),
        ("K", "Lakeview Hotel, lobby seating", "Customer changed 6 chairs", "hold"),
        ("M", "Oakwood Church, pews", "", "done"),
        ("Q", "Eastside Law, conference table", "", "ready"),
    ];
    let jobs: Vec<Value> = rows.iter().enumerate().map(|(i, (line, title, details, status))| {
        json!({"id": format!("sample-{}", i + 1), "line": line, "title": title, "details": details, "initials": (["MR", "KD", "TS", "AL"][i % 4]), "status": status, "revision": 1, "updated_by": "", "updated_ms": 0})
    }).collect();
    // `brand` is optional and only shown by the page: a company's name, logo (data: URIs) and the colour of each person's initials.
    json!({"jobs": jobs, "brand": {"legend": {"MR": "blue", "KD": "pink", "TS": "orange", "AL": "green"}}})
}

fn load(root: &Config) -> Value {
    read(&path(root), sample())
}

fn clean(v: &Value, key: &str, max: usize) -> Result<Option<String>, String> {
    let Some(t) = v[key].as_str() else { return Ok(None) };
    if t.chars().any(char::is_control) || t.chars().count() > max {
        return Err(format!("{key} must be at most {max} characters with no line breaks"));
    }
    Ok(Some(t.trim().to_string()))
}

fn view(b: &Value) -> Value {
    let jobs = b["jobs"].as_array().cloned().unwrap_or_default();
    let lines: Vec<Value> = LINES.chars().map(|c| {
        let code = c.to_string();
        json!({"line": code, "jobs": jobs.iter().filter(|j| s(j, "line") == code).collect::<Vec<_>>()})
    }).collect();
    json!({"ok": true, "sample_data": jobs.iter().any(|j| s(j, "id").starts_with("sample-")), "job_count": jobs.len(), "lines": lines, "brand": b["brand"]})
}

/// One board action: get, find, save, set_status or remove. Writes name who made them.
pub fn run(root: &Config, who: &str, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("get");
    if action == "get" {
        return Ok(view(&with_lock(|| load(root))));
    }
    if action == "find" {
        let (text, line, status) = (s(args, "text").to_lowercase(), s(args, "line").to_uppercase(), s(args, "status"));
        let b = with_lock(|| load(root));
        let hits: Vec<&Value> = b["jobs"].as_array().into_iter().flatten().filter(|j| {
            (text.is_empty() || format!("{} {}", s(j, "title"), s(j, "details")).to_lowercase().contains(&text))
                && (line.is_empty() || s(j, "line") == line)
                && (status.is_empty() || s(j, "status") == status)
        }).collect();
        return Ok(json!({"ok": true, "count": hits.len(), "matches": hits}));
    }
    if !["save", "set_status", "remove"].contains(&action) {
        return Err("action must be get, find, save, set_status or remove".to_string());
    }
    let (title, details, initials) = (clean(args, "title", 120)?, clean(args, "details", 240)?, clean(args, "initials", 6)?);
    let line = s(args, "line").to_uppercase();
    if !line.is_empty() && !(line.len() == 1 && LINES.contains(&line)) {
        return Err("line must be a letter from A to S".to_string());
    }
    let status = args["status"].as_str();
    if status.is_some_and(|t| !STATUSES.contains(&t)) {
        return Err("status must be open, hold, ready or done".to_string());
    }
    with_lock(|| {
        let mut b = load(root);
        let jobs = b["jobs"].as_array_mut().ok_or("the board file is damaged")?;
        let at = jobs.iter().position(|j| !s(args, "id").is_empty() && s(j, "id") == s(args, "id"));
        if action == "remove" {
            let at = at.ok_or("not_found: there is no job with that id")?;
            jobs.remove(at);
        } else {
            match at {
                Some(i) => {
                    let j = &mut jobs[i];
                    if args["expected_revision"].as_u64().is_some_and(|r| Some(r) != j["revision"].as_u64()) {
                        return Err(format!("conflict: someone changed this job (now revision {}). Read it again before changing it.", j["revision"]));
                    }
                    if action == "set_status" && status.is_none() {
                        return Err("set_status needs a status".to_string());
                    }
                    for (k, v) in [("title", title), ("details", details), ("initials", initials)] {
                        if let Some(v) = v.filter(|v| action == "save" && (k != "title" || !v.is_empty())) { j[k] = json!(v) }
                    }
                    if action == "save" && !line.is_empty() { j["line"] = json!(line) }
                    if let Some(t) = status { j["status"] = json!(t) }
                    j["revision"] = json!(j["revision"].as_u64().unwrap_or(0) + 1);
                    j["updated_by"] = json!(who);
                    j["updated_ms"] = json!(records::now_millis());
                }
                None if action == "save" && args["expected_revision"].is_null() => {
                    let title = title.filter(|t| !t.is_empty()).ok_or("a new job needs a title")?;
                    if line.is_empty() { return Err("a new job needs a line from A to S".to_string()) }
                    let id = if s(args, "id").is_empty() { format!("job-{}-{}", records::now_millis(), SEQ.fetch_add(1, Ordering::Relaxed)) } else { s(args, "id").to_string() };
                    jobs.push(json!({"id": id, "line": line, "title": title, "details": details.unwrap_or_default(), "initials": initials.unwrap_or_default(), "status": status.unwrap_or("open"), "revision": 1, "updated_by": who, "updated_ms": records::now_millis()}));
                }
                None => return Err("not_found: there is no job with that id (nothing was changed)".to_string()),
            }
        }
        write(&path(root), &b)?;
        Ok(view(&b))
    })
}
