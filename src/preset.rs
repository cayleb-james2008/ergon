//! Company preset: everything that makes one company's Ergon theirs (library
//! tools, skills, apps and prompts, tool packages, shared policies, desk
//! price book and people directory) in ONE JSON file that can be exported
//! from one box and applied to another. Secrets, logins, people's private
//! memory and live work records are never part of it.

use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Map, Value};
use std::path::Path;

const VERSION: u64 = 1;

/// The only files a preset may carry, relative to the root data dir.
pub const PORTABLE: &[&str] = &[
    "library.json",
    "tool_packages.json",
    "model_pricing.json",
    "company/company_memory.json",
    "company/routing_policy.json",
    "company/signal_rules.json",
    "company/desk/directory.json",
    "company/desk/price_book.json",
];

const SECRET_KEYS: &[&str] = &["secret", "password", "api_key", "apikey", "private_key", "access_token", "refresh_token"];

fn has_secret(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, v)| SECRET_KEYS.iter().any(|s| k.to_lowercase().contains(s)) || has_secret(v)),
        Value::Array(a) => a.iter().any(has_secret),
        _ => false,
    }
}

fn read(root: &Path, rel: &str) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(root.join(rel)).ok()?).ok()
}

pub fn export(root: &Path, name: &str, now_ms: u64) -> Value {
    let files: Map<String, Value> = PORTABLE
        .iter()
        .filter_map(|p| read(root, p).filter(|v| !has_secret(v)).map(|v| (p.to_string(), v)))
        .collect();
    json!({"ergon_preset": VERSION, "name": name, "created_ms": now_ms, "files": files})
}

/// Checks the whole file before anything is touched; returns (path, new|changed|same) per file.
pub fn preview(root: &Path, preset: &Value) -> Result<Vec<(String, &'static str)>, String> {
    if preset["ergon_preset"].as_u64() != Some(VERSION) {
        return Err("not an Ergon company preset (or a newer version)".into());
    }
    let files = preset["files"].as_object().ok_or("preset has no files")?;
    let mut out = Vec::new();
    for (path, v) in files {
        if !PORTABLE.contains(&path.as_str()) {
            return Err(format!("preset may not carry {path}"));
        }
        if has_secret(v) {
            return Err(format!("{path} contains a secret; presets never carry secrets"));
        }
        out.push((path.clone(), match read(root, path) {
            None => "new",
            Some(cur) if &cur == v => "same",
            Some(_) => "changed",
        }));
    }
    Ok(out)
}

/// Writes every changed file; the old copy is kept next to it as `<file>.before-preset`.
pub fn apply(root: &Path, preset: &Value) -> Result<Vec<(String, &'static str)>, String> {
    let plan = preview(root, preset)?;
    for (path, state) in plan.iter().filter(|(_, s)| *s != "same") {
        let full = root.join(path);
        if *state == "changed" {
            let _ = std::fs::copy(&full, full.with_file_name(format!("{}.before-preset", full.file_name().unwrap().to_string_lossy())));
        }
        let bytes = serde_json::to_vec_pretty(&preset["files"][path]).map_err(|e| e.to_string())?;
        atomic_write_bytes_with_mode(&full, &bytes, Some(0o600)).map_err(|e| format!("write {path}: {e}"))?;
    }
    Ok(plan)
}
