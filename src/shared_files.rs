//! The company files library: a shared drive that lives on the Ergon box.
//!
//! The fourth shared suite next to skills, tools/apps and subagents. Every person's agent can
//! list, read, save and fetch files; people use the same files from the Library screen.
//! Files sit under `<root>/company/files/<path>`; `<root>/company/files.json` records who saved each
//! one and which roles may see it (none listed = everyone). Writing over or deleting a file keeps
//! the old copy in `<root>/company/files-versions/`, and a deleted file is listed in
//! `<root>/company/files-removed.json` for 30 days so it can be put back, so nothing a person's agent does is final.

use crate::auth::Role;
use crate::import;
use crate::tripwire::now_ms;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());
pub const MAX_BYTES: usize = 25 * 1024 * 1024;

/// Runs `f` while no one else changes the company files list.
pub(crate) fn locked<T>(f: impl FnOnce() -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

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

/// Deletes company files nobody changed since `cutoff_ms`, and every kept older copy from before it (or with `dry`,
/// only counts the files). Returns how many files.
pub fn expire(root: &Path, cutoff_ms: u64, dry: bool) -> usize {
    fn prune(dir: &Path, cutoff_ms: u64) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                prune(&e.path(), cutoff_ms);
                let _ = std::fs::remove_dir(e.path()); // only succeeds when nothing is left in it
            } else if e.file_name().to_str().and_then(|n| n.parse::<u64>().ok()).is_some_and(|t| t < cutoff_ms) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let old: Vec<String> = idx.iter().filter(|(_, e)| e["updated_ms"].as_u64().is_some_and(|t| t > 0 && t < cutoff_ms)).map(|(p, _)| p.clone()).collect();
    if dry {
        return old.len();
    }
    for p in &old {
        idx.remove(p);
    }
    if !old.is_empty() && save(root, &idx).is_err() {
        return 0;
    }
    for p in &old {
        let _ = std::fs::remove_file(base(root).join("files").join(p));
    }
    prune(&base(root).join("files-versions"), cutoff_ms);
    old.len()
}

/// Who may see a file, from the agent's or the screen's words: "everyone" (or "all"), one role, or a list of roles. An unknown
/// role or any other shape is refused, so a typo or a wrong format never opens a file to everyone.
fn parse_roles(v: &Value) -> Result<Vec<String>, String> {
    let names: Vec<&str> = match v {
        Value::String(s) if matches!(s.trim().to_ascii_lowercase().as_str(), "everyone" | "all") => return Ok(vec![]),
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().map(|r| r.as_str().unwrap_or("")).collect(),
        _ => return Err(format!("roles must be \"everyone\" or a list of roles (use {})", Role::ALL.join(", "))),
    };
    let mut out = vec![];
    for r in names {
        let name = r.trim().to_ascii_lowercase();
        if matches!(name.as_str(), "everyone" | "all") {
            return Ok(vec![]);
        }
        Role::parse_strict(&name).ok_or_else(|| format!("unknown role \"{name}\" (use one of {})", Role::ALL.join(", ")))?;
        if !out.contains(&name) {
            out.push(name);
        }
    }
    // Every role listed is everyone: one plain setting, not six names on the screen.
    Ok(if Role::ALL.iter().all(|r| out.iter().any(|o| o == r)) { vec![] } else { out })
}

/// Copies the file's current bytes into the versions folder; the copy's name (its key) when that worked.
fn keep_old(root: &Path, path: &str, full: &Path) -> Option<String> {
    let bytes = std::fs::read(full).ok()?;
    let key = now_ms().to_string();
    let dest = base(root).join("files-versions").join(path).join(&key);
    std::fs::create_dir_all(dest.parent()?).ok()?;
    std::fs::write(dest, bytes).ok().map(|_| key)
}

/// How long a deleted file can be put back.
const KEEP_REMOVED_MS: u64 = 30 * 24 * 3600 * 1000;

fn removed_path(root: &Path) -> PathBuf {
    base(root).join("files-removed.json")
}

fn load_removed(root: &Path) -> Vec<Value> {
    std::fs::read(removed_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save_removed(root: &Path, gone: &[Value]) -> Result<(), String> {
    let bytes = serde_json::to_vec(gone).map_err(|e| e.to_string())?;
    crate::tools::atomic_write_bytes(&removed_path(root), &bytes).map_err(|e| format!("save removed list: {e}"))
}

fn removed_row(r: &Value) -> Value {
    let path = r["path"].as_str().unwrap_or("");
    json!({ "path": path, "name": path.rsplit('/').next().unwrap_or(path), "size": r["size"], "author": r["author"], "category": r["category"],
            "removed_ms": r["removed_ms"], "removed_by": r["removed_by"] })
}

fn row(path: &str, e: &Value) -> Value {
    let mut r = json!({ "path": path, "name": path.rsplit('/').next().unwrap_or(path), "size": e["size"], "mtime_ms": e["updated_ms"],
            "ext": path.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default(),
            "author": e["author"], "roles": e["roles"], "category": e["category"] });
    if crate::filing::waiting(e, true).is_some() {
        r["sorting"] = json!(true); // its category is only a first guess by name: the Files screen keeps looking
    }
    r
}

/// Files this person may see, newest first; `q` filters on the path or the category.
pub fn list(root: &Path, role: Role, person: &str, q: &str) -> Vec<Value> {
    let q = q.trim().to_lowercase();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<Value> = load(root).iter().filter(|(p, e)| can_see(e, role, person) && (p.to_lowercase().contains(&q) || e["category"].as_str().is_some_and(|c| c.to_lowercase().contains(&q)))).map(|(p, e)| {
        let mut r = row(p, e);
        r["mine"] = json!(e["author"] == person);
        r
    }).collect();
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
    let roles = roles.filter(|v| !v.is_null());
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

/// Change who may see a file (its roles) without touching its content. Author or admin only.
pub fn share(root: &Path, role: Role, person: &str, path: &str, roles: &Value) -> Result<Value, String> {
    let path = clean_path(path)?;
    let roles = parse_roles(roles)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let e = idx.get_mut(&path).filter(|e| can_see(e, role, person)).ok_or("no such company file")?;
    if !can_own(e, role, person) {
        return Err("only the person who saved this file, or an admin, can change who sees it".into());
    }
    e["roles"] = json!(roles);
    let e = e.clone();
    save(root, &idx)?;
    Ok(row(&path, &e))
}

/// Take a file off the shelf, for 30 days: it is listed under `removed` and `restore` puts it back as it was.
/// Author or admin only. Returns the removed entry.
pub fn delete(root: &Path, role: Role, person: &str, path: &str) -> Result<Value, String> {
    let path = clean_path(path)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    let e = idx.get(&path).filter(|e| can_see(e, role, person)).ok_or("no such file in the company files")?.clone();
    if !can_own(&e, role, person) {
        return Err("only the person who saved this file, or an admin, can delete it".into());
    }
    let full = base(root).join("files").join(&path);
    let version = if full.exists() { Some(keep_old(root, &path, &full).ok_or("could not keep a copy of that file, so it was not removed")?) } else { None };
    let now = now_ms();
    let mut gone: Vec<Value> = load_removed(root).into_iter().filter(|r| now.saturating_sub(r["removed_ms"].as_u64().unwrap_or(0)) < KEEP_REMOVED_MS).collect();
    let mut rec = json!({ "path": path, "author": e["author"], "roles": e["roles"], "size": e["size"], "removed_ms": now, "removed_by": person });
    for k in ["category", "cat_by"] {
        rec[k] = e[k].clone();
    }
    if let Some(v) = version {
        rec["version"] = json!(v);
        gone.push(rec.clone());
        save_removed(root, &gone)?;
    }
    let _ = std::fs::remove_file(full);
    idx.remove(&path);
    save(root, &idx)?;
    Ok(removed_row(&rec))
}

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

/// Files this person removed or may put back (their own, or any for an admin), newest first.
pub fn removed(root: &Path, role: Role, person: &str) -> Vec<Value> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let now = now_ms();
    let mut rows: Vec<Value> = load_removed(root).iter().filter(|r| can_own(r, role, person) && now.saturating_sub(r["removed_ms"].as_u64().unwrap_or(0)) < KEEP_REMOVED_MS).map(removed_row).collect();
    rows.reverse();
    rows
}

/// A name for a restored file that nothing else uses: "a.txt" becomes "a (restored).txt", then "a (restored 2).txt".
fn free_name(idx: &Index, path: &str) -> String {
    let taken = |p: &str| idx.keys().any(|k| k == p || k.starts_with(&format!("{p}/")) || p.starts_with(&format!("{k}/")));
    let (dir, file) = path.rsplit_once('/').map(|(d, f)| (format!("{d}/"), f)).unwrap_or((String::new(), path));
    let (stem, ext) = file.rsplit_once('.').filter(|(s, _)| !s.is_empty()).map(|(s, e)| (s, format!(".{e}"))).unwrap_or((file, String::new()));
    let mut cand = path.to_string();
    let mut n = 0;
    while taken(&cand) {
        n += 1;
        cand = format!("{dir}{stem} (restored{}){ext}", if n > 1 { format!(" {n}") } else { String::new() });
    }
    cand
}

/// Puts a removed file back as it was (who saved it, who sees it, its category). `removed_ms` picks one of several removals
/// of the same name; without it the latest. If the name has been used since, it comes back as "name (restored)".
pub fn restore(root: &Path, role: Role, person: &str, path: &str, removed_ms: Option<u64>) -> Result<Value, String> {
    let path = clean_path(path)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut gone = load_removed(root);
    let now = now_ms();
    let at = gone.iter().rposition(|r| r["path"] == path.as_str() && removed_ms.is_none_or(|m| r["removed_ms"] == m) && can_own(r, role, person) && now.saturating_sub(r["removed_ms"].as_u64().unwrap_or(0)) < KEEP_REMOVED_MS)
        .ok_or("nothing removed under that name that you can put back")?;
    let rec = gone[at].clone();
    let kept = base(root).join("files-versions").join(&path).join(rec["version"].as_str().unwrap_or(""));
    let bytes = std::fs::read(kept).map_err(|_| "the removed copy is no longer there".to_string())?;
    let mut idx = load(root);
    let dest = free_name(&idx, &path);
    let full = base(root).join("files").join(&dest);
    if let Some(dir) = full.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::tools::atomic_write_bytes(&full, &bytes).map_err(|e| format!("restore file: {e}"))?;
    let mut e = json!({ "author": rec["author"], "roles": rec["roles"], "size": bytes.len(), "updated_ms": now, "updated_by": person });
    for k in ["category", "cat_by"] {
        if !rec[k].is_null() {
            e[k] = rec[k].clone();
        }
    }
    idx.insert(dest.clone(), e.clone());
    save(root, &idx)?;
    gone.remove(at);
    save_removed(root, &gone)?;
    Ok(row(&dest, &e))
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

/// The first guess by name, only for a file nobody has put anywhere yet (checked under the lock, so it never replaces
/// an answer that arrived a moment earlier).
pub(crate) fn name_if_new(root: &Path, path: &str, category: &str) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut idx = load(root);
    if let Some(e) = idx.get_mut(path).filter(|e| e["category"].is_null()) {
        crate::filing::mark(e, category, "rules");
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
        .map(|t| json!({ "source": t["source"], "rows": t["rows"], "category": t["category"], "imported_ms": t["imported_ms"], "sorting": crate::filing::waiting(&t, true).is_some() })).collect();
    json!({ "files": files, "tables": tables, "categories": crate::filing::CATEGORIES })
}

/// Who sees a file, in plain words for the agent to quote.
fn visible_to(roles: &Value) -> String {
    match roles_of(&json!({ "roles": roles })) {
        r if r.is_empty() => "everyone".into(),
        r => format!("only {} (and the person who saved it, and admins)", r.join(", ")),
    }
}

/// Whom a new file is for. When the agent names nobody, the file stays with its saver and admins until their person has been
/// asked and said (`share`), so a private file never reaches everyone by the agent's default. A file already there keeps its roles.
fn audience(root: &Path, path: &str, args: &Value) -> Result<(Option<Value>, bool), String> {
    if args.get("roles").is_some_and(|v| !v.is_null()) || load(root).contains_key(&clean_path(path)?) {
        return Ok((args.get("roles").cloned(), false));
    }
    Ok((Some(json!(["admin"])), true))
}

/// A file saved with a `category` the person asked for goes straight under it, as their own pick (so Ergon never re-files
/// it). A made-up or placeholder name is ignored: the file is saved and Ergon files it.
fn under_asked_category(root: &Path, role: Role, person: &str, args: &Value, saved: Value, asked: bool) -> Result<String, String> {
    let saved = match args["category"].as_str().and_then(crate::filing::pick) {
        Some(c) => categorize(root, role, person, saved["path"].as_str().unwrap_or(""), Some(c))?,
        None => saved,
    };
    let mut out = json!({ "saved": saved, "visible_to": visible_to(&saved["roles"]) });
    if asked {
        out["next"] = json!(format!(
            "Nothing is shared yet. If your person's request already said who should see it, call company_files share now with exactly that and ask nothing. If not, ask once for all files saved this way: request_checkpoint with input_mode \"choice\", prompt \"Who should see {}?\" and choices [\"Everyone\", \"Only <one to three roles in plain words>\"] (admin, pm = project managers, ae = account execs, office, installer, member); then company_files share with their answer.",
            saved["name"].as_str().unwrap_or("this file")
        ));
    }
    Ok(out.to_string())
}

/// Agent tool `company_files`: list | read | write | save | get | share | delete | restore | categorize.
pub fn tool(cfg: &crate::Config, root: &Path, role: Role, person: &str, args: &Value) -> Result<String, String> {
    let path = args["path"].as_str().unwrap_or("");
    match args["action"].as_str().unwrap_or("list") {
        "list" if args["category"].as_str().is_some_and(|c| c.trim().eq_ignore_ascii_case("removed")) => Ok(json!({ "recently_removed_files": removed(root, role, person), "put_back_with": "company_files restore and the path; kept 30 days" }).to_string()),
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
            crate::growth_engine::may_share(root, &cfg.data_dir, person, &format!("{path}\n{content}"))?;
            let (roles, asked) = audience(root, path, args)?;
            let saved = write(root, role, person, path, content.as_bytes(), roles.as_ref()).and_then(|r| under_asked_category(root, role, person, args, r, asked));
            crate::filing::kick(cfg, root);
            saved
        }
        "save" => {
            let file = crate::tables::validate_workspace_rel_path(args["file"].as_str().unwrap_or("")).map_err(|e| e.to_string())?;
            let bytes = std::fs::read(cfg.workspace_dir.join(&file)).map_err(|_| format!("no workspace file \"{file}\""))?;
            let dest = if path.is_empty() { file.as_str() } else { path };
            let words = words_in(&cfg.workspace_dir.join(&file), &file, &bytes);
            crate::growth_engine::may_share(root, &cfg.data_dir, person, &format!("{dest}\n{words}"))?;
            let (roles, asked) = audience(root, dest, args)?;
            let saved = write(root, role, person, dest, &bytes, roles.as_ref()).and_then(|r| under_asked_category(root, role, person, args, r, asked));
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
        "share" => {
            let shared = share(root, role, person, path, args.get("roles").ok_or("share needs args.roles: \"everyone\" or a list like [\"office\", \"pm\"]")?);
            crate::filing::kick(cfg, root); // a file open to everyone may now be read for its category
            shared.map(|r| json!({ "visible_to": visible_to(&r["roles"]), "shared": r }).to_string())
        }
        "delete" => delete(root, role, person, path).map(|_| json!({ "deleted": path, "can_restore_for_30_days": true }).to_string()),
        "restore" => {
            let back = restore(root, role, person, path, None).map(|r| json!({ "restored": r }).to_string());
            crate::filing::kick(cfg, root);
            back
        }
        "categorize" => {
            let choice = crate::filing::parse_choice(args["category"].as_str().unwrap_or(""))?;
            let filed = match args["table"].as_str() {
                Some(source) => import::categorize(root, role, source, choice),
                None => categorize(root, role, person, path, choice),
            };
            crate::filing::kick(cfg, root);
            filed.map(|r| json!({ "filed": r }).to_string())
        }
        other => Err(format!("unknown action \"{other}\": use list, read, write, save, get, share, delete, restore or categorize")),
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
