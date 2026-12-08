//! The company files library: a shared drive that lives on the Ergon box.
//!
//! The fourth shared suite next to skills, tools/apps and subagents. Every person's agent can
//! list, read, save and fetch files; people use the same files from the Library screen.
//! Files sit under `<root>/company/files/<path>`; `<root>/company/files.json` records who saved each
//! one and which roles may see it (none listed = everyone). Writing over or deleting a file keeps
//! the old copy in `<root>/company/files-versions/`, so nothing a person's agent does is final.

use crate::auth::Role;
use crate::import;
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
            "author": e["author"], "roles": e["roles"], "category": e["category"] })
}

/// Files this person may see, newest first; `q` filters on the path or the category.
pub fn list(root: &Path, role: Role, person: &str, q: &str) -> Vec<Value> {
    let q = q.trim().to_lowercase();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<Value> = load(root).iter().filter(|(p, e)| can_see(e, role, person) && (p.to_lowercase().contains(&q) || e["category"].as_str().is_some_and(|c| c.to_lowercase().contains(&q)))).map(|(p, e)| row(p, e)).collect();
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
    let mut e = json!({ "author": author, "roles": new_roles, "size": bytes.len(), "updated_ms": now_ms(), "updated_by": person });
    for k in ["category", "cat_by"] {
        if let Some(v) = old.as_ref().and_then(|o| o.get(k)) {
            e[k] = v.clone(); // a file saved over keeps its category
        }
    }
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

/// Paths still waiting for a category, new arrivals first; `retry` also takes those filed by name while the model was
/// out of reach or answered badly fewer than three times. A file a person put in a category themselves is never listed.
pub(crate) fn unsorted(root: &Path, retry: bool) -> Vec<String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut out: Vec<(bool, String)> = load(root).into_iter().filter_map(|(p, e)| crate::filing::waiting(&e, retry).map(|again| (again, p))).collect();
    out.sort_by_key(|(again, _)| *again);
    out.into_iter().map(|(_, p)| p).collect()
}

/// The opening words of a file, for sorting it. Nothing for a file limited to some roles, a file too big to read
/// cheaply or one that is not text, so those are judged by name alone.
pub(crate) fn opening(root: &Path, path: &str) -> String {
    let open = {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        load(root).get(path).is_some_and(|e| roles_of(e).is_empty() && e["size"].as_u64().unwrap_or(0) <= 5 << 20)
    };
    if !open {
        return String::new();
    }
    let full = base(root).join("files").join(path);
    let text = match crate::docs::doc_kind(path) {
        Some(kind) => crate::docs::extract(&full, kind, None).map(|x| x.text).unwrap_or_default(),
        None => std::fs::read(&full).ok().and_then(|b| String::from_utf8(b).ok()).unwrap_or_default(),
    };
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

/// The filing clerk's choice (`by`: model, rules, or garbled for a bad answer). A category a person picked is never
/// overwritten, and a file deleted meanwhile is skipped.
pub(crate) fn set_category(root: &Path, path: &str, category: &str, by: &str) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    if let Some(e) = idx.get_mut(path).filter(|e| e["cat_by"] != "person") {
        crate::filing::mark(e, category, by);
        let _ = save(root, &idx);
    }
}

/// A person's (or their agent's) category for a file they can see; `None` gives it back to the filing clerk.
pub fn categorize(root: &Path, role: Role, person: &str, path: &str, category: Option<&str>) -> Result<Value, String> {
    let path = clean_path(path)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let e = idx.get_mut(&path).filter(|e| can_see(e, role, person)).ok_or("no such file in the company files")?;
    match category {
        Some(c) => {
            e["category"] = json!(c);
            e["cat_by"] = json!("person");
        }
        None => {
            e["category"] = Value::Null;
            e["cat_by"] = Value::Null;
        }
    }
    let r = row(&path, e);
    save(root, &idx)?;
    Ok(r)
}

/// What the Files screen and the agent's `list` show: the files this person may see, the imported tables
/// (for roles that may read imported data), and the categories, optionally narrowed to one.
pub fn listing(root: &Path, role: Role, person: &str, q: &str, category: &str) -> Value {
    let want = crate::filing::pick(category);
    let same = |c: &Value| category.trim().is_empty() || c.as_str() == want;
    let files: Vec<Value> = list(root, role, person, q).into_iter().filter(|f| same(&f["category"])).collect();
    let ql = q.trim().to_lowercase();
    let tables: Vec<Value> = import::query(root, role, "imports", (!ql.is_empty()).then_some(ql.as_str()), 10_000)
        .map(|(_, rows)| rows).unwrap_or_default().into_iter().filter(|t| same(&t["category"]))
        .map(|t| json!({ "source": t["source"], "rows": t["rows"], "category": t["category"], "imported_ms": t["imported_ms"] })).collect();
    json!({ "files": files, "tables": tables, "categories": crate::filing::CATEGORIES })
}

/// A file saved with a `category` goes straight under it, as the person's own pick (so Ergon never re-files it).
fn under_asked_category(root: &Path, role: Role, person: &str, args: &Value, saved: Value) -> Result<String, String> {
    let saved = match args["category"].as_str().filter(|c| !c.trim().is_empty()) {
        Some(c) => categorize(root, role, person, saved["path"].as_str().unwrap_or(""), crate::filing::parse_choice(c)?)?,
        None => saved,
    };
    Ok(json!({ "saved": saved }).to_string())
}

/// Agent tool `company_files`: list | read | write | save | get | delete | categorize.
pub fn tool(cfg: &crate::Config, root: &Path, role: Role, person: &str, args: &Value) -> Result<String, String> {
    let path = args["path"].as_str().unwrap_or("");
    match args["action"].as_str().unwrap_or("list") {
        "list" => Ok(listing(root, role, person, args["q"].as_str().unwrap_or(""), args["category"].as_str().unwrap_or("")).to_string()),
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
            let saved = write(root, role, person, path, content.as_bytes(), args.get("roles")).and_then(|r| under_asked_category(root, role, person, args, r));
            crate::filing::kick(cfg, root);
            saved
        }
        "save" => {
            let file = crate::tables::validate_workspace_rel_path(args["file"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            let bytes = std::fs::read(cfg.workspace_dir.join(&file)).map_err(|_| format!("no workspace file \"{file}\""))?;
            let dest = if path.is_empty() { file.as_str() } else { path };
            let saved = write(root, role, person, dest, &bytes, args.get("roles")).and_then(|r| under_asked_category(root, role, person, args, r));
            crate::filing::kick(cfg, root);
            saved
        }
        "get" => {
            let (row, bytes) = read(root, role, person, path)?;
            let name = row["name"].as_str().unwrap_or("file");
            let dest = crate::tools::sandbox_path_resolving(&cfg.workspace_dir, args["as"].as_str().unwrap_or(name), false)?;
            crate::tools::atomic_write_bytes(&dest, &bytes).map_err(|e| e.to_string())?;
            Ok(json!({ "copied_to": dest.strip_prefix(&cfg.workspace_dir).unwrap_or(&dest).to_string_lossy() }).to_string())
        }
        "delete" => delete(root, role, person, path).map(|_| json!({ "deleted": path }).to_string()),
        "categorize" => {
            let choice = crate::filing::parse_choice(args["category"].as_str().unwrap_or(""))?;
            let filed = match args["table"].as_str() {
                Some(source) => import::categorize(root, role, source, choice),
                None => categorize(root, role, person, path, choice),
            };
            crate::filing::kick(cfg, root);
            filed.map(|r| json!({ "filed": r }).to_string())
        }
        other => Err(format!("unknown action \"{other}\": use list, read, write, save, get, delete or categorize")),
    }
}
