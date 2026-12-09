//! Company preset: everything that makes one company's Ergon theirs (library
//! tools, skills, apps and prompts, tool packages, shared policies, desk
//! price book and people directory) in ONE JSON file that can be exported
//! from one box and applied to another. Secrets, logins, people's private
//! memory and live work records are never part of it.

use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Map, Value};
use std::path::Path;

pub const VERSION: u64 = 1;

/// The only files a preset may carry, relative to the root data dir.
pub const PORTABLE: &[&str] = &[
    "library.json",
    "tool_packages.json",
    "model_pricing.json",
    "company/company_memory.json",
    "company/org.json",
    "company/workflows.json",
    "company/routing_policy.json",
    "company/signal_rules.json",
    "company/desk/directory.json",
    "company/desk/estimating/price_book.json",
    "company/desk/jobs.json",
    "company/desk/estimating/config.json",
    "company/desk/estimating/contracts.json",
    "company/desk/board.json",
    "company/desk/suite.json",
    "company/files.json",
    "identity.json",
    "company/desk/mail.json",
    "company/site.json",
];

/// Whole folders a preset may also carry (the shared drive's files, imported company records), as base64.
const ASSET_DIRS: &[&str] = &["company/files/", "company/imports/", "workspace/website/"];
const MAX_ASSET_BYTES: usize = 64 * 1024 * 1024;

fn walk(dir: &Path, base: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, base, out) } else if let Ok(r) = p.strip_prefix(base) { out.push(r.to_string_lossy().replace('\\', "/")) }
    }
}

fn asset_ok(path: &str) -> bool {
    ASSET_DIRS.iter().any(|d| path.starts_with(d)) && !path.split('/').any(|c| c == ".." || c.is_empty() || c.starts_with('.')) && !path.contains('\\')
}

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

/// Sending quotes by itself is only ever switched on by an admin on the box itself: a preset always arrives in draft mode.
fn safe(rel: &str, mut v: Value) -> Value {
    if rel.ends_with("estimating/config.json") && v["default_mode"] == "auto" {
        v["default_mode"] = Value::from("draft");
    }
    // A preset never switches a live site on: edits stay previews until the company chooses production here.
    if rel.ends_with("company/site.json") {
        v["production"] = Value::Bool(false);
    }
    v
}

pub fn export(root: &Path, name: &str, now_ms: u64) -> Value {
    let files: Map<String, Value> = PORTABLE
        .iter()
        .filter_map(|p| read(root, p).filter(|v| !has_secret(v)).map(|v| (p.to_string(), safe(p, v))))
        .collect();
    let (mut paths, mut total) = (Vec::new(), 0);
    for d in ASSET_DIRS { walk(&root.join(d.trim_end_matches('/')), root, &mut paths) }
    paths.sort();
    let assets: Map<String, Value> = paths
        .into_iter()
        .filter(|p| asset_ok(p))
        .filter_map(|p| std::fs::read(root.join(&p)).ok().map(|b| (p, b)))
        .take_while(|(_, b)| { total += b.len(); total <= MAX_ASSET_BYTES })
        .map(|(p, b)| (p, json!(crate::desktop_control::encode_base64(&b))))
        .collect();
    json!({"ergon_preset": VERSION, "name": name, "created_ms": now_ms, "files": files, "assets": assets})
}

/// Generic portable preset that enables the optional office desk suite without
/// carrying any private customer or company data.
pub fn desk_suite_preset(now_ms: u64) -> Value {
    json!({
        "ergon_preset": VERSION,
        "name": "desk-suite",
        "created_ms": now_ms,
        "files": {
            "company/desk/suite.json": {
                "enabled": true,
                "app": "desk-suite",
                "features": ["estimating", "board", "leads", "orders", "mail", "price_book", "voice_words"]
            }
        },
        "assets": {}
    })
}

/// Checks the whole file before anything is touched; returns (path, new|changed|same) per file.
pub fn preview(root: &Path, preset: &Value) -> Result<Vec<(String, &'static str)>, String> {
    if preset["ergon_preset"].as_u64() != Some(VERSION) {
        return Err("not an Ergon company preset (or a newer version)".into());
    }
    let files = preset["files"].as_object().ok_or("preset has no files")?;
    let mut out = Vec::new();
    for (path, v) in preset["assets"].as_object().into_iter().flatten() {
        if !asset_ok(path) {
            return Err(format!("preset may not carry {path}"));
        }
        let bytes = crate::tripwire::base64_decode(v.as_str().ok_or("an asset is not text")?).ok_or_else(|| format!("{path} is not valid base64"))?;
        out.push((path.clone(), match std::fs::read(root.join(path)) {
            Err(_) => "new",
            Ok(cur) if cur == bytes => "same",
            Ok(_) => "changed",
        }));
    }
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
        if let Some(b64) = preset["assets"][path].as_str() {
            let bytes = crate::tripwire::base64_decode(b64).unwrap_or_default();
            atomic_write_bytes_with_mode(&full, &bytes, Some(0o600)).map_err(|e| format!("write {path}: {e}"))?;
            continue;
        }
        if *state == "changed" {
            let _ = std::fs::copy(&full, full.with_file_name(format!("{}.before-preset", full.file_name().unwrap().to_string_lossy())));
        }
        let bytes = serde_json::to_vec_pretty(&safe(path, preset["files"][path].clone())).map_err(|e| e.to_string())?;
        atomic_write_bytes_with_mode(&full, &bytes, Some(0o600)).map_err(|e| format!("write {path}: {e}"))?;
    }
    // The website travels as plain files; publishing needs it to be a git folder, so it becomes one here.
    let site = root.join("workspace/website");
    if site.is_dir() && !site.join(".git").exists() && plan.iter().any(|(p, _)| p.starts_with("workspace/website/")) {
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&site).args(["-c", "user.name=Ergon", "-c", "user.email=ergon@localhost"]).args(args).output().is_ok_and(|o| o.status.success());
        let _ = git(&["init", "-q"]) && git(&["add", "-A"]) && git(&["commit", "-q", "-m", "Company website"]);
    }
    Ok(plan)
}
