//! A space hosted from the sharer's own computer. The folder on that computer is the truth. The box keeps a working
//! copy that other people's agents use; each change an agent makes goes through to the computer before the agent is
//! told it worked, and edits made on the computer come back into the copy within seconds. Nobody else's agent ever
//! reaches the computer itself: only this module asks it, only about this one folder, and the computer enforces that
//! too (`root` on its file calls).

use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::space_files as files;
use crate::spaces::{self, Space};
use crate::tools::{atomic_write_bytes, path_lock};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const CALL_MS: u64 = 20_000;
/// The largest file that travels between the computer and the working copy.
const MAX_SYNC_FILE: u64 = 10 * 1024 * 1024;

/// The computer a space lives on, and the folder on it.
#[derive(Clone, Debug)]
pub struct Home {
    pub node: String,
    pub path: String,
    pub name: String,
}

impl Home {
    pub fn to_json(&self) -> Value {
        json!({"node": self.node, "path": self.path, "name": self.name})
    }

    pub fn from_json(v: &Value) -> Option<Home> {
        Some(Home { node: v["node"].as_str()?.to_string(), path: v["path"].as_str()?.to_string(), name: v["name"].as_str().unwrap_or("their computer").to_string() })
    }
}

/// A path that can only mean a folder on someone's computer, not one inside their workspace on the box.
pub fn is_computer_path(folder: &str) -> bool {
    let f = folder.trim();
    f.starts_with('/') || f.starts_with('~') || (f.len() > 2 && f.as_bytes()[1] == b':' && matches!(f.as_bytes()[2], b'/' | b'\\'))
}

pub fn online(s: &Space) -> bool {
    s.device.as_ref().is_some_and(|h| crate::remote_tunnel::is_node_connected(&h.node))
}

/// Fails with the plain reason when the space's computer is not connected (a space on the box is always fine).
pub fn need_online(s: &Space) -> Result<(), String> {
    match &s.device {
        Some(h) if !online(s) => Err(offline_words(h)),
        _ => Ok(()),
    }
}

fn offline_words(h: &Home) -> String {
    format!("The computer this space is kept on ({}) is not connected right now, so nothing can be saved to the shared folder until it is back. The last copy can still be read", h.name)
}

fn call(s: &Space, method: &str, mut params: Value) -> Result<Value, String> {
    let h = s.device.as_ref().ok_or("this space is not on a computer")?;
    if !crate::remote_tunnel::is_node_connected(&h.node) {
        return Err(offline_words(h));
    }
    if method != "fs.list" {
        params["root"] = json!(h.path);
    } else {
        params["path"] = json!(h.path);
    }
    crate::remote_tunnel::rpc_call_from_control(&h.node, method, params, &s.host, "employee", None, CALL_MS).map_err(|e| plain(&e, &h.name))
}

/// What went wrong with the computer, in words a person can read.
fn plain(e: &str, computer: &str) -> String {
    if e.contains("timed out") {
        format!("{computer} did not answer in time")
    } else if e.contains("os error 5") || e.contains("os error 13") || e.contains("os error 32") {
        format!("{computer} refused it: the file is read-only or open in another program")
    } else {
        e.to_string()
    }
}

fn read_remote(s: &Space, rel: &str) -> Result<Vec<u8>, String> {
    let got = call(s, "fs.read", json!({"path": rel, "base64": true}))?;
    crate::secret_store::base64_decode(got["content_base64"].as_str().unwrap_or(""))
}

// ---------------------------------------------------------------------------
// What the computer and the copy last agreed on
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Mark {
    sha: String,
    bytes: u64,
    /// The file's time on the computer, and in the working copy, when they last agreed.
    remote_mtime: u64,
    local_mtime: u64,
}

fn record_path(sdir: &Path) -> PathBuf {
    sdir.join("device.json")
}

fn load(sdir: &Path) -> BTreeMap<String, Mark> {
    let v: Value = std::fs::read_to_string(record_path(sdir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    v["files"].as_object().map(|o| o.iter().filter_map(|(k, m)| Some((k.clone(), Mark { sha: m["sha"].as_str()?.to_string(), bytes: m["bytes"].as_u64()?, remote_mtime: m["remote"].as_u64().unwrap_or(0), local_mtime: m["local"].as_u64().unwrap_or(0) }))).collect()).unwrap_or_default()
}

fn save(sdir: &Path, s: &Space, marks: &BTreeMap<String, Mark>, synced: bool) {
    let old: Value = std::fs::read_to_string(record_path(sdir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let files: serde_json::Map<String, Value> = marks.iter().map(|(k, m)| (k.clone(), json!({"sha": m.sha, "bytes": m.bytes, "remote": m.remote_mtime, "local": m.local_mtime}))).collect();
    let v = json!({"host": s.host, "files": files, "left_out": old["left_out"], "read_only": old["read_only"], "synced_ms": if synced { json!(now_millis()) } else { old["synced_ms"].clone() }});
    let _ = atomic_write_bytes(&record_path(sdir), v.to_string().as_bytes());
}

/// Files on the computer that are not shared because they are too big to copy, so the screen can say so.
pub fn left_out(root: &Path, id: &str) -> Vec<String> {
    let v: Value = std::fs::read_to_string(record_path(&spaces::dir(root, id))).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    v["left_out"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect()
}

pub fn synced_ms(root: &Path, id: &str) -> u64 {
    std::fs::read_to_string(record_path(&spaces::dir(root, id))).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["synced_ms"].as_u64()).unwrap_or(0)
}

fn mtime_of(path: &Path) -> u64 {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64)
}

/// What the computer holds: path -> (bytes, time), whether the list is whole, and which files it keeps read-only.
fn listing(s: &Space) -> Result<(BTreeMap<String, (u64, u64)>, bool, Vec<String>), String> {
    let got = call(s, "fs.list", json!({}))?;
    let files = got["files"].as_array().into_iter().flatten().filter_map(|f| Some((f["path"].as_str()?.to_string(), (f["bytes"].as_u64()?, f["mtime_ms"].as_u64().unwrap_or(0))))).collect();
    let read_only = got["files"].as_array().into_iter().flatten().filter(|f| f["read_only"].as_bool() == Some(true)).filter_map(|f| f["path"].as_str().map(str::to_string)).collect();
    Ok((files, got["complete"].as_bool().unwrap_or(false), read_only))
}

/// Whether the working copy of a file differs from what was last agreed (an edit that has not reached the computer).
fn edited_here(mirror: &Path, rel: &str, m: &Mark) -> bool {
    let full = mirror.join(rel);
    let Ok(md) = std::fs::metadata(&full) else { return true };
    if md.len() == m.bytes && mtime_of(&full) == m.local_mtime {
        return false;
    }
    std::fs::read(&full).map_or(true, |b| sha256_hex(&b) != m.sha)
}

// ---------------------------------------------------------------------------
// The computer to the copy
// ---------------------------------------------------------------------------

/// Brings what changed on the computer into the working copy. `first` makes whatever is there the starting state.
/// Returns how many files changed. Edits on the computer show in the changes as the sharer's own.
pub fn pull(root: &Path, s: &Space, first: bool) -> Result<usize, String> {
    if s.device.is_none() {
        return Ok(0);
    }
    let (sdir, mirror) = (spaces::dir(root, &s.id), spaces::folder_of(root, s));
    let lock = path_lock(&record_path(&sdir));
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let (remote, complete, read_only) = listing(s)?;
    let mut marks = load(&sdir);
    let mut changed = 0;
    for (rel, &(bytes, mtime)) in &remote {
        let known = marks.get(rel).cloned();
        if bytes > MAX_SYNC_FILE || known.as_ref().is_some_and(|m| m.bytes == bytes && m.remote_mtime == mtime) {
            continue;
        }
        let data = read_remote(s, rel)?;
        let sha = sha256_hex(&data);
        let full = mirror.join(rel);
        if let Some(m) = known.as_ref().filter(|m| m.sha == sha) {
            marks.insert(rel.clone(), Mark { remote_mtime: mtime, ..m.clone() });
            continue;
        }
        // The copy holds an edit that never reached the computer, and the computer changed too: both are kept.
        if let (true, Ok(mine)) = (known.as_ref().is_some_and(|m| edited_here(&mirror, rel, m)), std::fs::read(&full)) {
            files::hold(&sdir, rel, &s.host, &mine, Some(&data));
        }
        atomic_write_bytes(&full, &data).map_err(|e| format!("could not update {rel} in the working copy: {e}"))?;
        marks.insert(rel.clone(), Mark { sha, bytes, remote_mtime: mtime, local_mtime: mtime_of(&full) });
        changed += 1;
    }
    if complete {
        for rel in marks.keys().cloned().collect::<Vec<_>>() {
            if !remote.contains_key(&rel) && !edited_here(&mirror, &rel, &marks[&rel]) {
                let _ = std::fs::remove_file(mirror.join(&rel));
                marks.remove(&rel);
                changed += 1;
            }
        }
    }
    save(&sdir, s, &marks, true);
    if complete {
        let too_big: Vec<&String> = remote.iter().filter(|(_, v)| v.0 > MAX_SYNC_FILE).map(|(k, _)| k).collect();
        let mut rec: Value = std::fs::read_to_string(record_path(&sdir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
        if rec["left_out"] != json!(too_big) || rec["read_only"] != json!(read_only) {
            rec["left_out"] = json!(too_big);
            rec["read_only"] = json!(read_only);
            let _ = atomic_write_bytes(&record_path(&sdir), rec.to_string().as_bytes());
        }
    }
    if first {
        files::begin(&sdir, &mirror);
    } else {
        files::sweep(&sdir, &mirror, None);
    }
    if changed > 0 {
        crate::space_events::touch_dir(&sdir, "computer", &[]);
    }
    Ok(changed)
}

// ---------------------------------------------------------------------------
// The copy to the computer
// ---------------------------------------------------------------------------

/// Puts back the working copy of a file the way the computer has it (after a change that did not reach it).
fn undo_here(sdir: &Path, mirror: &Path, rel: &str, known: Option<&Mark>) {
    let full = mirror.join(rel);
    match known.and_then(|m| files::kept(sdir, &m.sha)) {
        Some(bytes) => {
            let _ = atomic_write_bytes(&full, &bytes);
        }
        None if known.is_none() => {
            let _ = std::fs::remove_file(&full);
        }
        None => {}
    }
}

/// Sends every change in the working copy to the computer. Either all of it arrives, or what did not is put back in
/// the copy and the reason is returned, so an agent is never told something was saved that was not. A file that
/// changed on the computer meanwhile is not overwritten: the agent's version is held beside it.
pub fn push(root: &Path, s: &Space, by: &str) -> Result<usize, String> {
    if s.device.is_none() {
        return Ok(0);
    }
    let (sdir, mirror) = (spaces::dir(root, &s.id), spaces::folder_of(root, s));
    let lock = path_lock(&record_path(&sdir));
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut marks = load(&sdir);
    let here = files::files(&mirror);
    let mut dirty: Vec<(String, Vec<u8>)> = Vec::new();
    for f in &here {
        let rel = f["path"].as_str().unwrap_or("").to_string();
        let (size, mtime) = (f["size"].as_u64().unwrap_or(0), f["mtime_ms"].as_u64().unwrap_or(0));
        match marks.get(&rel) {
            Some(m) if m.bytes == size && m.local_mtime == mtime => {}
            known => {
                let Ok(bytes) = std::fs::read(mirror.join(&rel)) else { continue };
                if known.is_some_and(|m| m.sha == sha256_hex(&bytes)) {
                    marks.entry(rel).and_modify(|m| m.local_mtime = mtime);
                } else {
                    dirty.push((rel, bytes));
                }
            }
        }
    }
    let gone: Vec<String> = marks.keys().filter(|k| !here.iter().any(|f| f["path"] == k.as_str())).cloned().collect();
    if dirty.is_empty() && gone.is_empty() {
        save(&sdir, s, &marks, false);
        return Ok(0);
    }
    let h = s.device.as_ref().ok_or("this space is not on a computer")?;
    let (mut sent, mut held, mut failed): (Vec<(String, usize)>, Vec<String>, Option<String>) = (Vec::new(), Vec::new(), None);
    for (rel, bytes) in &dirty {
        let known = marks.get(rel).cloned();
        let step = if bytes.len() as u64 > MAX_SYNC_FILE {
            Err(format!("{rel} is over 10 MB, which is too large to share from a computer"))
        } else {
            let mut params = json!({"path": rel, "content_base64": crate::tripwire::base64_encode(bytes)});
            if let Some(m) = &known {
                params["expected_sha256"] = json!(m.sha);
            }
            call(s, "fs.write", params).map(|_| ())
        };
        match step {
            Ok(()) => {
                marks.insert(rel.clone(), Mark { sha: sha256_hex(bytes), bytes: bytes.len() as u64, remote_mtime: 0, local_mtime: mtime_of(&mirror.join(rel)) });
                sent.push((rel.clone(), bytes.len()));
            }
            Err(e) if e.contains("conflict:") => {
                // It changed on the computer since the copy was taken: take their version, keep the agent's beside it.
                match read_remote(s, rel) {
                    Ok(theirs) => {
                        held.push(files::hold(&sdir, rel, by, bytes, Some(&theirs)));
                        let _ = atomic_write_bytes(&mirror.join(rel), &theirs);
                        marks.insert(rel.clone(), Mark { sha: sha256_hex(&theirs), bytes: theirs.len() as u64, remote_mtime: 0, local_mtime: mtime_of(&mirror.join(rel)) });
                    }
                    Err(e) => failed = failed.or(Some(e)),
                }
            }
            Err(e) => {
                failed = failed.or(Some(e));
                undo_here(&sdir, &mirror, rel, known.as_ref());
            }
        }
    }
    for rel in &gone {
        let known = marks.get(rel).cloned();
        match call(s, "fs.remove", json!({"path": rel, "expected_sha256": known.as_ref().map(|m| m.sha.clone())})) {
            Ok(_) => {
                marks.remove(rel);
                sent.push((rel.clone(), 0));
            }
            Err(e) => {
                failed = failed.or(Some(e));
                undo_here(&sdir, &mirror, rel, known.as_ref());
            }
        }
    }
    // The computer's own times for what was just sent, so the next look does not read them all again.
    if let Ok((remote, _, _)) = listing(s) {
        for (rel, _) in &sent {
            if let (Some(m), Some(&(bytes, mtime))) = (marks.get_mut(rel), remote.get(rel)) {
                if bytes == m.bytes {
                    m.remote_mtime = mtime;
                }
            }
        }
    }
    save(&sdir, s, &marks, true);
    if !sent.is_empty() || !held.is_empty() {
        crate::space_events::touch_dir(&sdir, "computer", &[]);
    }
    match (failed, held.first()) {
        (Some(e), _) => Err(format!("{} could not be saved ({e}). Nothing you changed there was kept", h.name)),
        (None, Some(why)) => Err(why.clone()),
        (None, None) => Ok(sent.len()),
    }
}

/// What the agent running on this thread has just changed goes through to the computer, or the tool call fails.
pub fn after_tool() -> Result<(), String> {
    let Some(sdir) = files::current_dir().filter(|d| record_path(d).is_file()) else { return Ok(()) };
    let (Some(id), Some(root)) = (sdir.file_name().and_then(|n| n.to_str()), sdir.parent().and_then(Path::parent)) else { return Ok(()) };
    let Some(s) = spaces::load(root, id) else { return Ok(()) };
    push(root, &s, &files::current_person().unwrap_or_default()).map(|_| ())
}

// ---------------------------------------------------------------------------
// Keeping the copy fresh
// ---------------------------------------------------------------------------

/// Looks at every computer-hosted space now and then: edits made on the computer reach the copy, and everyone is told
/// when the computer goes or comes back. Busy spaces are looked at every few seconds, idle ones rarely.
pub fn watch(root: PathBuf) {
    static UP: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let _ = std::thread::Builder::new().name("ergon-space-sync".to_string()).spawn(move || {
        // A share that was cut off (the box stopped mid-copy) leaves a folder with no record: nothing can show it, so clear it.
        for e in std::fs::read_dir(root.join("spaces")).into_iter().flatten().flatten() {
            let old = e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a > std::time::Duration::from_secs(3600)));
            if old && e.path().is_dir() && !e.path().join("space.json").exists() {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
        let mut last: HashMap<String, std::time::Instant> = HashMap::new();
        while !crate::server::shutdown_requested() {
            std::thread::sleep(std::time::Duration::from_secs(2));
            for s in spaces::all(&root).into_iter().filter(|s| s.device.is_some() && !s.closed) {
                let up = online(&s);
                let was = UP.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).insert(format!("{}:{}", root.display(), s.id), up);
                if was.is_some_and(|w| w != up) {
                    crate::space_events::touch(&root, &s.id, "computer");
                }
                let busy = spaces::anyone_here(&s.id) || !files::working_people(&s.id).is_empty();
                let due = last.get(&s.id).is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(if busy { 4 } else { 45 }));
                if up && due {
                    last.insert(s.id.clone(), std::time::Instant::now());
                    let _ = pull(&root, &s, false);
                }
            }
        }
    });
}
