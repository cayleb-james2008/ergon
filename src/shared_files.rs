//! The company files library: a shared drive that lives on the Ergon box.
//!
//! The fourth shared suite next to skills, tools/apps and subagents. Every person's agent can
//! list, read, save and fetch files; people use the same files from the Library screen.
//! Files sit under `<root>/company/files/<path>`; `<root>/company/files.json` records who saved each
//! one and which roles may see it (none listed = everyone). Writing over or deleting a file keeps
//! the old copy in `<root>/company/files-versions/`, so nothing a person's agent does is final.

use crate::auth::Role;
use crate::tripwire::now_ms;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
pub const MAX_BYTES: usize = 25 * 1024 * 1024;

fn base(root: &Path) -> PathBuf {
    root.join("company")
}

fn index_path(root: &Path) -> PathBuf {
    base(root).join("files.json")
}

type Index = BTreeMap<String, Value>;

fn load(root: &Path) -> Index {
    std::fs::read(index_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(root: &Path, idx: &Index) -> Result<(), String> {
    let bytes = serde_json::to_vec(idx).map_err(|e| e.to_string())?;
    crate::tools::atomic_write_bytes(&index_path(root), &bytes).map_err(|e| format!("save file list: {e}"))
}

/// One safe relative path: no `..`, no hidden or empty parts, no drive letters or backslashes.
pub fn clean_path(raw: &str) -> Result<String, String> {
    let p = raw.trim().trim_start_matches("./");
    let bad = p.is_empty()
        || p.len() > 240
        || p.starts_with('/')
        || p.contains(['\\', ':', '\0'])
        || p.chars().any(|c| c.is_control())
        || p.split('/').any(|s| s.is_empty() || s.starts_with('.') || s.len() > 200);
    if bad {
        return Err("that file name isn't allowed: use a plain name like \"estimates/2026/bleachers.pdf\"".into());
    }
    Ok(p.to_string())
}

fn roles_of(e: &Value) -> Vec<String> {
    e["roles"].as_array().map(|a| a.iter().filter_map(|r| r.as_str().map(String::from)).collect()).unwrap_or_default()
}

fn can_see(e: &Value, role: Role, person: &str) -> bool {
    let roles = roles_of(e);
    roles.is_empty() || role.is_admin() || e["author"] == person || roles.iter().any(|r| r == role.as_str())
}

fn can_own(e: &Value, role: Role, person: &str) -> bool {
    role.is_admin() || e["author"] == person
}

/// Visible roles from an optional list; unknown role names are refused so a typo never hides a file from everyone.
fn parse_roles(v: &Value) -> Result<Vec<String>, String> {
    let mut out = vec![];
    for r in v.as_array().into_iter().flatten() {
        let name = r.as_str().unwrap_or("").trim().to_ascii_lowercase();
        Role::parse_strict(&name).ok_or_else(|| format!("unknown role \"{name}\" (use one of {})", Role::ALL.join(", ")))?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Ok(out)
}

fn keep_old(root: &Path, path: &str, full: &Path) {
    if let Ok(bytes) = std::fs::read(full) {
        let dest = base(root).join("files-versions").join(path).join(now_ms().to_string());
        if let Some(dir) = dest.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(dest, bytes);
    }
}

fn row(path: &str, e: &Value) -> Value {
    json!({ "path": path, "name": path.rsplit('/').next().unwrap_or(path), "size": e["size"], "mtime_ms": e["updated_ms"],
            "ext": path.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default(),
            "author": e["author"], "roles": e["roles"] })
}

/// Files this person may see, newest first; `q` filters on the path.
pub fn list(root: &Path, role: Role, person: &str, q: &str) -> Vec<Value> {
    let q = q.trim().to_lowercase();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<Value> = load(root).iter().filter(|(p, e)| can_see(e, role, person) && p.to_lowercase().contains(&q)).map(|(p, e)| row(p, e)).collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r["mtime_ms"].as_u64().unwrap_or(0)));
    rows
}

/// The file's bytes and its row, if this person may see it.
pub fn read(root: &Path, role: Role, person: &str, path: &str) -> Result<(Value, Vec<u8>), String> {
    let path = clean_path(path)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = load(root).get(&path).cloned().filter(|e| can_see(e, role, person)).ok_or("no such file in the company files")?;
    let bytes = std::fs::read(base(root).join("files").join(&path)).map_err(|_| "no such file in the company files".to_string())?;
    Ok((row(&path, &e), bytes))
}

/// Save a file. Anyone who can see an existing file may replace it (the old copy is kept); only its
/// author or an admin may change who can see it.
pub fn write(root: &Path, role: Role, person: &str, path: &str, bytes: &[u8], roles: Option<&Value>) -> Result<Value, String> {
    let path = clean_path(path)?;
    if bytes.len() > MAX_BYTES {
        return Err("files over 25 MB cannot be saved to the company files".into());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let old = idx.get(&path).cloned();
    if let Some(o) = &old {
        if !can_see(o, role, person) {
            return Err("a file with that name already exists and you can't see it: pick another name".into());
        }
        if roles.is_some() && !can_own(o, role, person) {
            return Err("only the person who saved this file, or an admin, can change who sees it".into());
        }
    }
    // A file lives at one path: a folder name and a file name can't be the same thing.
    let clash = idx.keys().any(|k| k.starts_with(&format!("{path}/")) || path.starts_with(&format!("{k}/")));
    if clash {
        return Err("that name collides with a folder or file already there".into());
    }
    let new_roles = match roles {
        Some(v) => parse_roles(v)?,
        None => old.as_ref().map(roles_of).unwrap_or_default(),
    };
    let full = base(root).join("files").join(&path);
    keep_old(root, &path, &full);
    if let Some(dir) = full.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::tools::atomic_write_bytes(&full, bytes).map_err(|e| format!("save file: {e}"))?;
    let author = old.as_ref().map(|o| o["author"].clone()).unwrap_or(json!(person));
    let e = json!({ "author": author, "roles": new_roles, "size": bytes.len(), "updated_ms": now_ms(), "updated_by": person });
    idx.insert(path.clone(), e.clone());
    save(root, &idx)?;
    Ok(row(&path, &e))
}

/// Take a file off the shelf (its last copy stays in the versions folder). Author or admin only.
pub fn delete(root: &Path, role: Role, person: &str, path: &str) -> Result<(), String> {
    let path = clean_path(path)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let e = idx.get(&path).filter(|e| can_see(e, role, person)).ok_or("no such file in the company files")?;
    if !can_own(e, role, person) {
        return Err("only the person who saved this file, or an admin, can delete it".into());
    }
    let full = base(root).join("files").join(&path);
    keep_old(root, &path, &full);
    let _ = std::fs::remove_file(full);
    idx.remove(&path);
    save(root, &idx)
}

/// Agent tool `company_files`: list | read | write | save | get | delete.
/// The text of a file an agent is about to share, for `may_share` to judge. A long sheet of rows
/// is the business's records, not a write-up of a test, so only the file's name counts for it.
fn words_in(full: &Path, rel: &str, bytes: &[u8]) -> String {
    let sheet = |t: String| if t.lines().count() > 100 { String::new() } else { t };
    let lower = rel.to_ascii_lowercase();
    match crate::docs::doc_kind(rel) {
        Some(kind) => {
            let Ok(doc) = crate::docs::extract(full, kind, None) else { return String::new() };
            if doc.sheets.is_empty() {
                return doc.text;
            }
            doc.sheets.iter().filter_map(|s| crate::docs::extract(full, kind, Some(s)).ok()).map(|x| sheet(x.text)).collect::<Vec<_>>().join("\n")
        }
        None if lower.ends_with(".csv") || lower.ends_with(".tsv") => sheet(String::from_utf8_lossy(bytes).into_owned()),
        None => String::from_utf8_lossy(bytes).into_owned(),
    }
}

pub fn tool(cfg: &crate::Config, root: &Path, role: Role, person: &str, args: &Value) -> Result<String, String> {
    let path = args["path"].as_str().unwrap_or("");
    match args["action"].as_str().unwrap_or("list") {
        "list" => Ok(json!({ "files": list(root, role, person, args["q"].as_str().unwrap_or("")) }).to_string()),
        "read" => {
            let (row, bytes) = read(root, role, person, path)?;
            let rel = row["path"].as_str().unwrap_or("");
            let text = match crate::docs::doc_kind(rel) {
                Some(kind) => crate::docs::extract(&base(root).join("files").join(rel), kind, args["sheet"].as_str()).map(|x| x.text).ok(),
                None => String::from_utf8(bytes).ok(),
            };
            match text {
                Some(t) => Ok(json!({ "file": row, "text": t.chars().take(60_000).collect::<String>(), "truncated": t.chars().count() > 60_000 }).to_string()),
                None => Err("that file isn't text: use action \"get\" to copy it into your workspace".into()),
            }
        }
        "write" => {
            let content = args["content"].as_str().ok_or("write needs args.content (use action \"save\" to file a workspace file)")?;
            crate::growth_engine::may_share(root, &cfg.data_dir, person, &format!("{path}\n{content}"))?;
            write(root, role, person, path, content.as_bytes(), args.get("roles")).map(|r| json!({ "saved": r }).to_string())
        }
        "save" => {
            let file = crate::tables::validate_workspace_rel_path(args["file"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            let bytes = std::fs::read(cfg.workspace_dir.join(&file)).map_err(|_| format!("no workspace file \"{file}\""))?;
            let dest = if path.is_empty() { file.as_str() } else { path };
            let words = words_in(&cfg.workspace_dir.join(&file), &file, &bytes);
            crate::growth_engine::may_share(root, &cfg.data_dir, person, &format!("{dest}\n{words}"))?;
            write(root, role, person, dest, &bytes, args.get("roles")).map(|r| json!({ "saved": r }).to_string())
        }
        "get" => {
            let (row, bytes) = read(root, role, person, path)?;
            let name = row["name"].as_str().unwrap_or("file");
            let dest = crate::tools::sandbox_path_resolving(&cfg.workspace_dir, args["as"].as_str().unwrap_or(name), false)?;
            crate::tools::atomic_write_bytes(&dest, &bytes).map_err(|e| e.to_string())?;
            Ok(json!({ "copied_to": dest.strip_prefix(&cfg.workspace_dir).unwrap_or(&dest).to_string_lossy() }).to_string())
        }
        "delete" => delete(root, role, person, path).map(|_| json!({ "deleted": path }).to_string()),
        other => Err(format!("unknown action \"{other}\": use list, read, write, save, get or delete")),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn long_rows_are_records_and_a_short_table_is_a_write_up() {
        let at = std::path::Path::new("unused");
        let words = |rows: usize| super::words_in(at, "results.CSV", "bundle,lost\n".repeat(rows).as_bytes());
        assert!(words(3).contains("bundle"));
        assert_eq!(words(101), "");
        assert!(super::words_in(at, "report.md", "bundle lost\n".repeat(101).as_bytes()).contains("bundle"), "a long report is still a write-up");
    }
}
