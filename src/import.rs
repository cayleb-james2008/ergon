//! Bring a company's older data (exports, spreadsheets, anything an agent can
//! read from another system) into the shared company database, so every agent
//! can query it. One dataset per source; importing a source again replaces it.

use crate::auth::Role;
use crate::company_db::{add_company_memory, company_dir, delete_company_memory, load_company_memory};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::{tables, Config};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

const MAX_ROWS: usize = 50_000;
const MAX_CELL_CHARS: usize = 2_000;

fn dataset_path(root: &Path, source: &str) -> PathBuf {
    company_dir(root).join("imports").join(format!("{source}.json"))
}

fn clean_source(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    let ok = !s.is_empty() && s.len() <= 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok { Ok(s) } else { Err("source must be 1-40 letters, digits, - or _ (for example quickbooks-2023)".into()) }
}

/// Rows from an agent that read them from any other system (API, MCP, mail, a page).
fn rows_from_json(columns: &Value, rows: &Value) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let cols: Vec<String> = columns.as_array().ok_or("columns must be a list of names")?
        .iter().map(|c| c.as_str().unwrap_or("").trim().to_string()).collect();
    if cols.is_empty() || cols.iter().any(|c| c.is_empty()) { return Err("columns must be non-empty names".into()); }
    let data = rows.as_array().ok_or("rows must be a list of lists")?.iter().map(|r| {
        let cells = r.as_array().ok_or("each row must be a list")?;
        Ok((0..cols.len()).map(|i| match cells.get(i) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(v) => v.to_string(),
        }).collect())
    }).collect::<Result<Vec<_>, &str>>()?;
    Ok((cols, data))
}

/// Import a workspace file (`file`) or rows the agent supplies (`columns` + `rows`).
/// Returns a short plain-words result for the agent.
pub fn import_records(cfg: &Config, root: &Path, role: Role, author: &str, args: &Value) -> Result<String, String> {
    if !role.can_manage_clients() {
        return Err(format!("forbidden: role '{}' cannot import company data", role.as_str()));
    }
    let source = clean_source(args["source"].as_str().unwrap_or(""))?;
    let (columns, rows) = match args["file"].as_str().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => {
            let t = tables::load_table(cfg, f, args["sheet"].as_str()).map_err(|e| format!(
                "{e}. Supported: .csv, .tsv, .xlsx, .json (list of objects). For anything else (a database, an app, a PDF, mail), read it with your other tools and pass columns + rows, or call learn_task."))?;
            (t.columns, t.rows)
        }
        None => rows_from_json(&args["columns"], &args["rows"])?,
    };
    if rows.is_empty() { return Err("nothing to import: no rows".into()); }
    if rows.len() > MAX_ROWS { return Err(format!("too many rows ({}); import at most {MAX_ROWS} per source, split by year or type", rows.len())); }
    let columns: Vec<String> = columns.iter().enumerate()
        .map(|(i, c)| if c.trim().is_empty() { format!("column_{}", i + 1) } else { c.trim().to_string() }).collect();
    let data: Vec<Value> = rows.iter().map(|r| {
        let mut o = Map::new();
        for (c, v) in columns.iter().zip(r) { o.insert(c.clone(), json!(v.chars().take(MAX_CELL_CHARS).collect::<String>())); }
        Value::Object(o)
    }).collect();
    let doc = json!({ "source": source, "origin": args["origin"].as_str().unwrap_or("").chars().take(200).collect::<String>(),
        "columns": columns, "imported_ms": now_millis(), "imported_by": author, "rows": data });
    atomic_write_bytes_with_mode(&dataset_path(root, &source), doc.to_string().as_bytes(), Some(0o600))
        .map_err(|e| format!("save import: {e}"))?;
    // One company-memory line per source so every agent knows the data exists.
    let tag = format!("[import:{source}] ");
    for e in load_company_memory(root).iter().filter(|e| e.content.starts_with(&tag)) {
        let _ = delete_company_memory(root, role, &e.id);
    }
    let shown: Vec<&str> = columns.iter().take(25).map(String::as_str).collect();
    let note = format!("{tag}{} rows imported from '{source}'. Columns: {}. Search with query_company_db table=imported query=<words>.", rows.len(), shown.join(", "));
    add_company_memory(root, role, author, "fact", "company", &note).map_err(|(_, m)| m)?;
    Ok(json!({ "ok": true, "source": source, "rows": rows.len(), "columns": columns }).to_string())
}

fn datasets(root: &Path) -> Vec<Value> {
    let Ok(dir) = std::fs::read_dir(company_dir(root).join("imports")) else { return vec![] };
    let mut v: Vec<Value> = dir.flatten()
        .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
    v.sort_by(|a, b| a["source"].as_str().cmp(&b["source"].as_str()));
    v
}

/// `imports`: one row per source. `imported`: every row of every source, each tagged with `_source`.
pub fn query_rows(root: &Path, role: Role, table: &str) -> Result<Vec<Value>, (u16, String)> {
    if !role.can_manage_clients() {
        return Err((403, "forbidden: role cannot read imported company data".into()));
    }
    let sets = datasets(root);
    Ok(if table == "imports" {
        sets.iter().map(|d| json!({ "source": d["source"], "rows": d["rows"].as_array().map_or(0, Vec::len),
            "columns": d["columns"], "imported_ms": d["imported_ms"], "origin": d["origin"] })).collect()
    } else {
        sets.iter().flat_map(|d| d["rows"].as_array().into_iter().flatten().map(|r| {
            let mut o = r.as_object().cloned().unwrap_or_default();
            o.insert("_source".into(), d["source"].clone());
            Value::Object(o)
        })).collect()
    })
}

pub fn count(root: &Path) -> usize {
    datasets(root).iter().map(|d| d["rows"].as_array().map_or(0, Vec::len)).sum()
}
