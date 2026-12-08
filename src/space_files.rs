//! What changed in a shared folder, who changed it, and how to put it back.
//!
//! Every state of every file the space has seen is kept by its SHA-256 under `blobs/`, so any change can be undone
//! later. A running agent's writes are checked against what it last read: if someone else got there first, its
//! version is held beside theirs and nobody is overwritten.

use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A single file kept for undo may be at most this large; a bigger one is still listed but cannot be put back.
const MAX_KEPT: u64 = 16 * 1024 * 1024;
/// shortcut: one folder walk, no watcher; fine for a job folder, upgrade if a space holds tens of thousands of files.
const MAX_FILES: usize = 5000;
const MAX_SHOWN_TEXT: usize = 200_000;
/// Word and Excel files are zipped, so the file is bigger than the words in it.
const MAX_SHOWN_OFFICE: usize = 5_000_000;

/// One agent's run inside a space.
pub struct ActiveRun {
    pub space: String,
    pub person: String,
    pub batch: String,
    host: String,
    /// Looking and proposing only: nothing it does may change a file.
    suggest: bool,
    folder: PathBuf,
    /// The sha of each file when the run started (None = it did not exist).
    start: BTreeMap<String, String>,
    reads: Mutex<HashMap<String, Option<String>>>,
    touched: Mutex<HashSet<String>>,
    /// Files this run wrote only to make a Word or PDF from: they go when the run ends.
    helpers: Mutex<HashSet<String>>,
    sdir: PathBuf,
    /// The last few things the agent did, newest last: tool, the file it names, when it began, and whether it is over.
    /// The newest is what it is doing this moment, for everyone watching the space.
    doing: Mutex<Vec<Step>>,
    /// What the person asked for, in their words, so everyone can see what the agent is on.
    task: Mutex<String>,
}

pub type Step = (String, Option<String>, u64, bool);

static ACTIVE: Mutex<Vec<Arc<ActiveRun>>> = Mutex::new(Vec::new());

thread_local! {
    static CURRENT: RefCell<Option<Arc<ActiveRun>>> = const { RefCell::new(None) };
}

/// The person whose agent is running on this thread inside a space.
pub fn current_person() -> Option<String> {
    CURRENT.with(|c| c.borrow().as_ref().map(|r| r.person.clone()))
}

/// (person, host, suggest-only) of the agent running on this thread inside a space.
pub fn current() -> Option<(String, String, bool)> {
    CURRENT.with(|c| c.borrow().as_ref().map(|r| (r.person.clone(), r.host.clone(), r.suggest)))
}

fn active_in(space: &str) -> Vec<Arc<ActiveRun>> {
    ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|r| r.space == space).cloned().collect()
}

/// The agent on this thread is about to use a tool: whoever watches the space sees what and on which file, as it happens.
pub fn note_doing(tool: &str, args: &Value) {
    CURRENT.with(|c| {
        let Some(run) = c.borrow().as_ref().cloned() else { return };
        let file = ["path", "to", "from", "file", "input_file"].iter().find_map(|k| args[*k].as_str()).and_then(|p| rel_in(&run, &run.folder.join(p.trim_start_matches("./"))));
        let mut steps = run.doing.lock().unwrap_or_else(|p| p.into_inner());
        steps.push((tool.to_string(), file, now_millis(), false));
        if steps.len() > 4 {
            steps.remove(0);
        }
        crate::space_events::touch_dir(&run.sdir, "doing", &[]);
    });
}

/// The tool the agent was using has finished; until its next one it is thinking, and the screen should say so.
pub fn note_done() {
    CURRENT.with(|c| {
        let Some(run) = c.borrow().as_ref().cloned() else { return };
        let mut steps = run.doing.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(last) = steps.last_mut() {
            last.3 = true;
            crate::space_events::touch_dir(&run.sdir, "doing", &[]);
        }
    });
}

/// The agent on this thread says what it was asked to do.
pub fn note_task(text: &str) {
    CURRENT.with(|c| {
        if let Some(run) = c.borrow().as_ref() {
            *run.task.lock().unwrap_or_else(|p| p.into_inner()) = text.chars().take(160).collect();
            crate::space_events::touch_dir(&run.sdir, "doing", &[]);
        }
    });
}

/// For each agent working in the space: who, what it was asked, and its last few steps (the newest is the one it is on).
pub fn doing_in(space: &str) -> Vec<(String, String, Vec<Step>)> {
    active_in(space).iter().map(|r| (r.person.clone(), r.task.lock().unwrap_or_else(|p| p.into_inner()).clone(), r.doing.lock().unwrap_or_else(|p| p.into_inner()).clone())).collect()
}

pub fn working_people(space: &str) -> Vec<String> {
    let mut v: Vec<String> = active_in(space).iter().map(|r| r.person.clone()).collect();
    v.sort();
    v.dedup();
    v
}

/// Keeps the run registered for as long as it lives; the last act is to account for what the run changed.
pub struct RunGuard(Arc<ActiveRun>);

impl RunGuard {
    pub fn enter(sdir: &Path, space: &str, folder: &Path, person: &str, host: &str, suggest: bool) -> RunGuard {
        let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_path_buf());
        // Edits made outside Ergon since the last look are accounted for first, so they are never blamed on this run.
        let _ = sweep(sdir, &folder, None);
        let start = load_manifest(sdir).into_iter().map(|(k, e)| (k, e.sha)).collect();
        let run = Arc::new(ActiveRun {
            space: space.to_string(),
            person: person.to_string(),
            batch: format!("run-{}-{}", now_millis(), crate::new_thread_id()),
            host: host.to_string(),
            suggest,
            folder,
            start,
            reads: Mutex::new(HashMap::new()),
            touched: Mutex::new(HashSet::new()),
            helpers: Mutex::new(HashSet::new()),
            sdir: sdir.to_path_buf(),
            doing: Mutex::new(Vec::new()),
            task: Mutex::new(String::new()),
        });
        ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).push(run.clone());
        CURRENT.with(|c| *c.borrow_mut() = Some(run.clone()));
        crate::space_events::touch_dir(sdir, "run", &[]);
        RunGuard(run)
    }
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        CURRENT.with(|c| *c.borrow_mut() = None);
        // The Markdown a Word or PDF was made from is a stand-in the agent wrote for itself: it is not left in the shared folder.
        for rel in self.0.helpers.lock().unwrap_or_else(|p| p.into_inner()).iter() {
            if safe_rel(rel).is_ok() && !self.0.start.contains_key(rel) {
                let _ = std::fs::remove_file(self.0.folder.join(rel));
            }
        }
        let _ = sweep(&self.0.sdir, &self.0.folder, Some(&*self.0));
        ACTIVE.lock().unwrap_or_else(|p| p.into_inner()).retain(|r| !Arc::ptr_eq(r, &self.0));
        crate::space_events::touch_dir(&self.0.sdir, "run", &[]);
    }
}

// ---------------------------------------------------------------------------
// What the folder held last time we looked
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Entry {
    sha: String,
    size: u64,
    mtime: u64,
}

fn manifest_path(sdir: &Path) -> PathBuf {
    sdir.join("manifest.json")
}

fn load_manifest(sdir: &Path) -> BTreeMap<String, Entry> {
    let v: Value = std::fs::read_to_string(manifest_path(sdir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    v.as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(k, e)| Some((k.clone(), Entry { sha: e["sha"].as_str()?.to_string(), size: e["size"].as_u64()?, mtime: e["mtime"].as_u64().unwrap_or(0) })))
                .collect()
        })
        .unwrap_or_default()
}

fn save_manifest(sdir: &Path, m: &BTreeMap<String, Entry>) {
    let v: serde_json::Map<String, Value> = m.iter().map(|(k, e)| (k.clone(), json!({"sha": e.sha, "size": e.size, "mtime": e.mtime}))).collect();
    let _ = atomic_write_bytes(&manifest_path(sdir), Value::Object(v).to_string().as_bytes());
}

fn blob(sdir: &Path, sha: &str) -> PathBuf {
    sdir.join("blobs").join(sha)
}

fn keep(sdir: &Path, sha: &str, bytes: &[u8]) {
    let p = blob(sdir, sha);
    if !p.exists() && bytes.len() as u64 <= MAX_KEPT {
        let _ = atomic_write_bytes(&p, bytes);
    }
}

fn walk(folder: &Path) -> Vec<(String, PathBuf, u64, u64)> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
            if name.starts_with('.') || md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else if md.is_file() && out.len() < MAX_FILES {
                let rel = e.path().strip_prefix(folder).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                let mtime = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                out.push((rel, e.path(), md.len(), mtime));
            }
        }
    }
    out
}

fn changes_path(sdir: &Path) -> PathBuf {
    sdir.join("changes.jsonl")
}

fn append_line(path: &Path, v: &Value) {
    use std::io::Write as _;
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{v}");
    }
}

/// Looks at the folder and records whatever changed since the last look. `by` is the run that is finishing (None for a
/// plain look). A file another running agent has touched is left for that agent to account for.
pub fn sweep(sdir: &Path, folder: &Path, by: Option<&ActiveRun>) -> Vec<Value> {
    let _lock = crate::tools::path_lock(&manifest_path(sdir));
    let _g = _lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut man = load_manifest(sdir);
    let space = sdir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let others: Vec<Arc<ActiveRun>> = active_in(space).into_iter().filter(|r| by.is_none_or(|b| !std::ptr::eq(Arc::as_ptr(r), b as *const _))).collect();
    let owned_elsewhere = |rel: &str| others.iter().any(|r| r.touched.lock().unwrap_or_else(|p| p.into_inner()).contains(rel));
    // A change nobody's write hook saw (a move, a helper's write) belongs to the one run that was alone in the space.
    let sole = by.filter(|_| others.is_empty());
    // Edits made outside Ergon are never one batch with each other, so putting one back leaves the rest alone.
    let outside = format!("outside-{}", now_millis());
    let who = |rel: &str| -> (Option<String>, String) {
        match by {
            Some(b) if b.touched.lock().unwrap_or_else(|p| p.into_inner()).contains(rel) => (Some(b.person.clone()), b.batch.clone()),
            _ => match sole {
                Some(b) => (Some(b.person.clone()), b.batch.clone()),
                None => (outside_as(sdir), outside.clone()),
            },
        }
    };
    let mut made = Vec::new();
    let mut seen = HashSet::new();
    let mut dirty = false;
    for (rel, full, size, mtime) in walk(folder) {
        seen.insert(rel.clone());
        let known = man.get(&rel).cloned();
        if known.as_ref().is_some_and(|e| e.size == size && e.mtime == mtime) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&full) else { continue };
        let sha = sha256_hex(&bytes);
        dirty = true;
        if known.as_ref().is_some_and(|e| e.sha == sha) {
            man.insert(rel, Entry { sha, size, mtime });
            continue;
        }
        if owned_elsewhere(&rel) {
            seen.remove(&rel);
            continue;
        }
        keep(sdir, &sha, &bytes);
        let (person, batch) = who(&rel);
        made.push(json!({"id": format!("ch-{}-{}", now_millis(), made.len()), "ts": now_millis(), "by": person, "batch": batch, "op": if known.is_some() { "edit" } else { "create" },
            "path": rel, "before": known.as_ref().map(|e| e.sha.clone()), "after": sha, "kept": size <= MAX_KEPT}));
        man.insert(rel, Entry { sha, size, mtime });
    }
    for (rel, e) in man.clone() {
        if !seen.contains(&rel) && !owned_elsewhere(&rel) {
            let (person, batch) = who(&rel);
            made.push(json!({"id": format!("ch-{}-{}", now_millis(), made.len()), "ts": now_millis(), "by": person, "batch": batch, "op": "delete", "path": rel, "before": e.sha, "after": null, "kept": true}));
            man.remove(&rel);
            dirty = true;
        }
    }
    for c in &made {
        append_line(&changes_path(sdir), c);
    }
    if dirty {
        save_manifest(sdir, &man);
    }
    made
}

/// A space kept from someone's own computer: changes nobody's agent made there are that person's own edits.
fn outside_as(sdir: &Path) -> Option<String> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(sdir.join("device.json")).ok()?).ok()?;
    v["host"].as_str().map(str::to_string)
}

/// Starts keeping a folder: everything in it now is the first state, with no changes yet.
pub fn begin(sdir: &Path, folder: &Path) {
    let mut man = BTreeMap::new();
    for (rel, full, size, mtime) in walk(folder) {
        if let Ok(bytes) = std::fs::read(&full) {
            let sha = sha256_hex(&bytes);
            keep(sdir, &sha, &bytes);
            man.insert(rel, Entry { sha, size, mtime });
        }
    }
    save_manifest(sdir, &man);
}

// ---------------------------------------------------------------------------
// Hooks the file tools call
// ---------------------------------------------------------------------------

fn rel_in(run: &ActiveRun, full: &Path) -> Option<String> {
    // The file may not exist yet: resolve its nearest existing parent, then put the name back.
    let mut tail = Vec::new();
    let mut cur = full.to_path_buf();
    let base = loop {
        if let Ok(c) = cur.canonicalize() {
            break c;
        }
        tail.push(cur.file_name()?.to_os_string());
        if !cur.pop() {
            return None;
        }
    };
    let resolved = tail.iter().rev().fold(base, |p, n| p.join(n));
    let rel = resolved.strip_prefix(&run.folder).ok()?;
    let rel = rel.to_string_lossy().replace('\\', "/");
    (!rel.is_empty() && !rel.split('/').any(|s| s.starts_with('.'))).then_some(rel)
}

/// An agent in a space has just opened this file: later writes are judged against what it saw.
pub fn note_read(full: &Path, bytes: &[u8]) {
    CURRENT.with(|c| {
        if let Some(run) = c.borrow().as_ref() {
            if let Some(rel) = rel_in(run, full) {
                run.reads.lock().unwrap_or_else(|p| p.into_inner()).insert(rel, Some(sha256_hex(bytes)));
            }
        }
    });
}

/// A file the computer keeps read-only stays that way: an agent may not change, remove or move it, nor get round that by
/// renaming it and writing a new one in its place.
pub fn refuse_if_read_only(full: &Path, what: &str) -> Result<(), String> {
    CURRENT.with(|c| {
        let Some(run) = c.borrow().as_ref().cloned() else { return Ok(()) };
        let Some(rel) = rel_in(&run, full) else { return Ok(()) };
        if read_only_files(&run.sdir).contains(&rel) {
            return Err(format!("{rel} is read-only on the computer this space is kept on, so it cannot be {what} from here. Tell the person; do not rename, delete or recreate it to get round that"));
        }
        Ok(())
    })
}

/// Files the sharer's computer marks read-only (noted at each look at the computer).
pub fn read_only_files(sdir: &Path) -> Vec<String> {
    let v: Value = std::fs::read_to_string(sdir.join("device.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    v["read_only"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect()
}

/// Called before any file write. Refuses (and holds the agent's version) when someone changed the file since the agent
/// last looked at it.
pub fn guard_write(full: &Path, bytes: &[u8]) -> Result<(), String> {
    refuse_if_read_only(full, "changed")?;
    let allowed = unheld(full, bytes);
    if allowed.is_ok() {
        claim(full);
    }
    allowed
}

/// The file is this agent's from here on: a look at the folder while the change is being made (someone opening the
/// space) must not record it as someone else's. Called just before the change, so it is never later than the change.
pub fn claim(full: &Path) {
    CURRENT.with(|c| {
        if let Some(run) = c.borrow().as_ref() {
            if let Some(rel) = rel_in(run, full) {
                run.touched.lock().unwrap_or_else(|p| p.into_inner()).insert(rel);
            }
        }
    });
}

fn unheld(full: &Path, bytes: &[u8]) -> Result<(), String> {
    CURRENT.with(|c| {
        let Some(run) = c.borrow().as_ref().cloned() else { return Ok(()) };
        let Some(rel) = rel_in(&run, full) else { return Ok(()) };
        let now = std::fs::read(full).ok();
        // The same words are already there: nothing to hold beside anything.
        if now.as_deref() == Some(bytes) {
            return Ok(());
        }
        let now_sha = now.as_ref().map(|b| sha256_hex(b));
        let base = run.reads.lock().unwrap_or_else(|p| p.into_inner()).get(&rel).cloned().unwrap_or_else(|| run.start.get(&rel).cloned());
        if now_sha == base {
            return Ok(());
        }
        Err(hold(&run.sdir, &rel, &run.person, bytes, now.as_deref()))
    })
}

/// Keeps an agent's version beside the one that is there now, for the people in the space to pick from, and says so
/// in words the agent can act on.
pub fn hold(sdir: &Path, rel: &str, by: &str, mine: &[u8], theirs: Option<&[u8]>) -> String {
    if theirs == Some(mine) {
        return format!("{rel} already says the same thing, so nothing needed saving.");
    }
    let mine_sha = sha256_hex(mine);
    keep(sdir, &mine_sha, mine);
    let theirs_sha = theirs.map(sha256_hex);
    if let (Some(sha), Some(b)) = (&theirs_sha, theirs) {
        keep(sdir, sha, b);
    }
    let id = format!("cf-{}-{}", now_millis(), crate::new_thread_id());
    let rec = json!({"id": id, "ts": now_millis(), "path": rel, "by": by, "mine": mine_sha, "theirs": theirs_sha, "status": "open"});
    let _ = atomic_write_bytes(&sdir.join("conflicts").join(format!("{id}.json")), rec.to_string().as_bytes());
    crate::space_events::touch_dir(sdir, "held", &[]);
    format!("held: someone else changed {rel} since you read it, so your version of {rel} was NOT saved over theirs. It is kept beside theirs for the people in this space to pick from. Read {rel} again and redo your change on top of the current version.")
}

/// A state of a file kept earlier (None when it was too large to keep).
pub fn kept(sdir: &Path, sha: &str) -> Option<Vec<u8>> {
    std::fs::read(blob(sdir, sha)).ok()
}

/// A Word or PDF was just made from `rel`. When this run wrote that file itself (it was not in the folder before) and the
/// person did not ask for it, it was only a stand-in and goes when the run ends, so the shared folder holds the document and
/// not the notes behind it. True when it will go.
pub fn note_helper(rel: &str) -> bool {
    CURRENT.with(|c| {
        let Some(run) = c.borrow().as_ref().filter(|r| !r.start.contains_key(rel)).cloned() else { return false };
        // A file the person asked for by name or in its own format (Markdown, text, CSV, a copy to keep) is theirs to keep: when
        // in doubt nothing is removed.
        let ask = run.task.lock().unwrap_or_else(|p| p.into_inner()).to_lowercase();
        if [rel.to_lowercase().as_str(), ".md", "markdown", "text", "txt", "csv", "plain", "keep", "both", "twice", "copy"].iter().any(|w| ask.contains(w)) || ask.split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with("edit")) {
            return false;
        }
        run.helpers.lock().unwrap_or_else(|p| p.into_inner()).insert(rel.to_string());
        true
    })
}

/// The folder (`<root>/spaces/<id>`) of the space the agent on this thread is working in.
pub fn current_dir() -> Option<PathBuf> {
    CURRENT.with(|c| c.borrow().as_ref().map(|r| r.sdir.clone()))
}

/// The file's words as they were before its newest change, so the screen can mark what that change added. A change an
/// agent is still making is not recorded yet: the record then still holds the version it started from. A file that is new
/// has no earlier words (empty). None: nothing to compare (not changed since the space began, or not kept).
pub fn before_latest(sdir: &Path, folder: &Path, rel: &str) -> Result<Option<String>, String> {
    let now = sha256_hex(&read_file(folder, rel)?);
    let recorded = load_manifest(sdir).get(rel).map(|e| e.sha.clone());
    let from = if recorded.as_deref() != Some(now.as_str()) {
        recorded
    } else {
        let all = changes(sdir);
        let Some(newest) = all.iter().rev().find(|c| c["path"] == rel && matches!(c["op"].as_str(), Some("edit" | "create")) && c["undone_by"].is_null()) else { return Ok(None) };
        newest["before"].as_str().map(str::to_string)
    };
    Ok(match from {
        None => Some(String::new()),
        Some(sha) => std::fs::read(blob(sdir, &sha)).ok().and_then(|b| words_of(rel, &b)),
    })
}

/// A file's words as the screen draws them: plain text as is, a Word document as markdown, an Excel workbook as its first
/// sheet in comma separated rows. None for anything else (a picture, a PDF) or a file that cannot be read.
pub fn words_of(rel: &str, bytes: &[u8]) -> Option<String> {
    use crate::docs;
    match rel.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("docx") if bytes.len() <= MAX_SHOWN_OFFICE => docs::docx_to_markdown(bytes).ok(),
        Some("xlsx") if bytes.len() <= MAX_SHOWN_OFFICE => docs::xlsx_sheets(bytes).ok()?.into_iter().next().map(|s| docs::rows_to_csv(&s.rows)),
        Some("docx" | "xlsx") => None,
        _ if bytes.len() <= MAX_SHOWN_TEXT => String::from_utf8(bytes.to_vec()).ok(),
        _ => None,
    }
}

fn words_at(sdir: &Path, rel: &str, sha: Option<&str>) -> Value {
    sha.and_then(|sha| std::fs::read(blob(sdir, sha)).ok()).and_then(|b| words_of(rel, &b)).map_or(Value::Null, |t| json!(t))
}

/// The bytes of a file as one recorded change left it (`before`: as it was before the change); None when not kept.
pub fn change_bytes(sdir: &Path, rel: &str, id: &str, before: bool) -> Option<Vec<u8>> {
    let all = changes(sdir);
    let c = all.iter().find(|c| c["id"] == id && c["path"] == rel)?;
    if (before && c["op"] == "create") || (!before && c["op"] == "delete") {
        return None;
    }
    std::fs::read(blob(sdir, c[if before { "before" } else { "after" }].as_str()?)).ok()
}

/// What one recorded change did to its file: the words before and after. A file the change made has no words before (empty),
/// one it removed none after. Null when the state was not kept or is not text.
pub fn change_texts(sdir: &Path, rel: &str, id: &str) -> Option<(Value, Value)> {
    let all = changes(sdir);
    let c = all.iter().find(|c| c["id"] == id && c["path"] == rel)?;
    let before = if c["op"] == "create" { json!("") } else { words_at(sdir, rel, c["before"].as_str()) };
    let after = if c["op"] == "delete" { json!("") } else { words_at(sdir, rel, c["after"].as_str()) };
    Some((before, after))
}

/// The file's words when the space began keeping it (empty when a change made it); None when nothing ever changed it or
/// those words were not kept.
pub fn text_at_start(sdir: &Path, rel: &str) -> Option<String> {
    let first = changes(sdir).into_iter().find(|c| c["path"] == rel)?;
    if first["op"] == "create" {
        return Some(String::new());
    }
    words_at(sdir, rel, first["before"].as_str()).as_str().map(str::to_string)
}

/// Called after a write went through.
pub fn wrote(full: &Path, bytes: &[u8]) {
    CURRENT.with(|c| {
        if let Some(run) = c.borrow().as_ref() {
            if let Some(rel) = rel_in(run, full) {
                // Written again after the export: it is the agent's deliverable now, not a stand-in.
                run.helpers.lock().unwrap_or_else(|p| p.into_inner()).remove(&rel);
                run.reads.lock().unwrap_or_else(|p| p.into_inner()).insert(rel.clone(), Some(sha256_hex(bytes)));
                run.touched.lock().unwrap_or_else(|p| p.into_inner()).insert(rel);
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Reading the record, putting things back
// ---------------------------------------------------------------------------

/// The changes, oldest first, each marked with the change that undid it (if any).
pub fn changes(sdir: &Path) -> Vec<Value> {
    let mut all: Vec<Value> = std::fs::read_to_string(changes_path(sdir)).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let undone: HashMap<String, String> = all.iter().filter(|c| c["op"] == "revert").filter_map(|c| Some((c["reverts"].as_str()?.to_string(), c["id"].as_str()?.to_string()))).collect();
    for c in &mut all {
        if let Some(by) = c["id"].as_str().and_then(|id| undone.get(id)) {
            c["undone_by"] = json!(by);
        }
    }
    all
}

fn text_of(sdir: &Path, sha: Option<&str>) -> Value {
    let Some(sha) = sha else { return Value::Null };
    match std::fs::read(blob(sdir, sha)) {
        Ok(b) if b.len() <= MAX_SHOWN_TEXT => std::str::from_utf8(&b).map_or(Value::Null, |s| json!(s)),
        _ => Value::Null,
    }
}

fn safe_rel(rel: &str) -> Result<&str, String> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains(['\\', ':']) || rel.split('/').any(|s| s.is_empty() || s == ".." || s.starts_with('.')) {
        return Err("that path is not inside the shared folder".into());
    }
    Ok(rel)
}

/// Puts a file back as it was before the changes picked by `pick`, newest first. A file someone changed again since is
/// left alone and reported with both versions unless `force` is set.
pub fn revert(sdir: &Path, folder: &Path, by: &str, pick: &dyn Fn(&Value) -> bool, force: bool) -> Result<Value, String> {
    let all = changes(sdir);
    let mut targets: Vec<&Value> = all.iter().filter(|c| c["op"] != "revert" && c["undone_by"].is_null() && pick(c)).collect();
    if targets.is_empty() {
        return Err("there is no change like that to put back".into());
    }
    // A file the computer keeps read-only cannot be put back from here: say so before anything is touched.
    let locked = read_only_files(sdir);
    if let Some(p) = targets.iter().filter_map(|c| c["path"].as_str()).find(|p| locked.iter().any(|l| l == p)) {
        return Err(format!("{p} is read-only on the computer this space is kept on, so it cannot be put back from here"));
    }
    targets.reverse();
    let (mut done, mut skipped) = (vec![], vec![]);
    let _lock = crate::tools::path_lock(&manifest_path(sdir));
    let _g = _lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut man = load_manifest(sdir);
    for c in targets {
        let rel = safe_rel(c["path"].as_str().unwrap_or(""))?;
        let full = folder.join(rel);
        let now_sha = std::fs::read(&full).ok().map(|b| sha256_hex(&b));
        let after = c["after"].as_str().map(str::to_string);
        if now_sha != after && !force {
            skipped.push(json!({"change": c["id"], "path": rel, "why": "changed again since", "theirs": text_of(sdir, now_sha.as_deref()), "wanted": text_of(sdir, c["before"].as_str())}));
            continue;
        }
        if let Some(sha) = now_sha.as_deref() {
            if let Ok(b) = std::fs::read(&full) {
                keep(sdir, sha, &b);
            }
        }
        match c["before"].as_str() {
            Some(before) => {
                let bytes = std::fs::read(blob(sdir, before)).map_err(|_| format!("{rel} is too large to have been kept, so it cannot be put back"))?;
                atomic_write_bytes(&full, &bytes).map_err(|e| format!("could not put {rel} back: {e}"))?;
                let md = std::fs::metadata(&full).ok();
                man.insert(rel.to_string(), Entry { sha: before.to_string(), size: bytes.len() as u64, mtime: md.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64) });
            }
            None => {
                let _ = std::fs::remove_file(&full);
                man.remove(rel);
            }
        }
        let rec = json!({"id": format!("ch-{}-r{}", now_millis(), done.len()), "ts": now_millis(), "by": by, "batch": format!("revert-{}", now_millis()), "op": "revert", "reverts": c["id"],
            "path": rel, "before": now_sha, "after": c["before"], "kept": true});
        append_line(&changes_path(sdir), &rec);
        done.push(json!({"change": c["id"], "path": rel, "now": if c["before"].is_null() { "removed" } else { "put back" }}));
    }
    save_manifest(sdir, &man);
    Ok(json!({"put_back": done, "left_alone": skipped}))
}

/// Held versions waiting for a pick, each with both texts when they are small enough to show.
pub fn conflicts(sdir: &Path, folder: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = std::fs::read_dir(sdir.join("conflicts"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_str::<Value>(&std::fs::read_to_string(e.path()).ok()?).ok())
        .filter(|c| c["status"] == "open")
        .map(|mut c| {
            c["mine_text"] = text_of(sdir, c["mine"].as_str());
            c["theirs_text"] = text_of(sdir, c["theirs"].as_str());
            // Saved again since it was held: show what is there now, and say the held version can no longer be put in place.
            let now = c["path"].as_str().and_then(|p| std::fs::read(folder.join(p)).ok());
            if now.as_deref().map(sha256_hex).as_deref() != c["theirs"].as_str() {
                c["theirs_text"] = now.filter(|b| b.len() <= MAX_SHOWN_TEXT).and_then(|b| String::from_utf8(b).ok()).map_or(Value::Null, |t| json!(t));
                c["changed_since"] = json!(true);
            }
            c
        })
        .collect();
    out.sort_by_key(|c| c["ts"].as_u64().unwrap_or(0));
    out
}

/// Settles a held version: `mine` puts it in place (as a change by its author), `theirs` keeps what is there.
pub fn resolve(sdir: &Path, folder: &Path, id: &str, use_mine: bool, resolver: &str) -> Result<Value, String> {
    if id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err("no such held version".into());
    }
    let path = sdir.join("conflicts").join(format!("{id}.json"));
    let mut rec: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).filter(|c: &Value| c["status"] == "open").ok_or("no such held version")?;
    let rel = safe_rel(rec["path"].as_str().unwrap_or(""))?.to_string();
    if use_mine {
        let bytes = std::fs::read(blob(sdir, rec["mine"].as_str().unwrap_or(""))).map_err(|_| "that version was too large to keep")?;
        let full = folder.join(&rel);
        let before = std::fs::read(&full).ok().map(|b| sha256_hex(&b));
        // The card shows the file as it was when this was held: if anyone saved since, the held version would wipe their newer work.
        if before.as_deref() != rec["theirs"].as_str() {
            return Err(format!("{rel} changed again after this was held, so putting the held version in place would overwrite the newer edit. Keep what is there, or ask an agent to redo the change on the current version"));
        }
        atomic_write_bytes(&full, &bytes).map_err(|e| format!("could not save {rel}: {e}"))?;
        let sha = sha256_hex(&bytes);
        let _lock = crate::tools::path_lock(&manifest_path(sdir));
        let _g = _lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut man = load_manifest(sdir);
        let mtime = std::fs::metadata(&full).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
        man.insert(rel.clone(), Entry { sha: sha.clone(), size: bytes.len() as u64, mtime });
        save_manifest(sdir, &man);
        append_line(&changes_path(sdir), &json!({"id": format!("ch-{}-c", now_millis()), "ts": now_millis(), "by": rec["by"], "batch": format!("pick-{id}"), "op": if before.is_some() { "edit" } else { "create" }, "path": rel, "before": before, "after": sha, "kept": true}));
    }
    rec["status"] = json!(if use_mine { "mine" } else { "theirs" });
    rec["resolved_by"] = json!(resolver);
    let _ = atomic_write_bytes(&path, rec.to_string().as_bytes());
    Ok(json!({"path": rel, "kept": rec["status"]}))
}

/// The files in the folder, for people who can look but are not the host.
pub fn files(folder: &Path) -> Vec<Value> {
    let mut v: Vec<Value> = walk(folder).into_iter().map(|(rel, _, size, mtime)| json!({"path": rel, "size": size, "mtime_ms": mtime})).collect();
    v.sort_by(|a, b| a["path"].as_str().cmp(&b["path"].as_str()));
    v
}

pub fn read_file(folder: &Path, rel: &str) -> Result<Vec<u8>, String> {
    let rel = safe_rel(rel)?;
    let full = crate::tools::sandbox_path(folder, rel)?;
    std::fs::read(full).map_err(|_| "no such file in this space".to_string())
}
