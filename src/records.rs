//! The day-to-day records: the work log, the decisions inbox and the
//! offers inbox, plus the brief / today / graph assemblies built from
//! them. All per-person, all plain JSON files in the person's data
//! dir, all written by the app itself (never by the UI layer faking
//! state the agent did not produce).

use crate::library::{Library, Suite};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{sandbox_path_resolving, slugify, truncate, Config};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Every records store is a JSON file maintained by load → mutate →
/// save. The server is threaded and the same person can be reached
/// from desktop, phone and API at once, so those sequences are
/// serialised through this lock — without it, concurrent writers
/// silently lose each other's records (and mint colliding ids from
/// the same loaded length). The lock is never held across a model
/// call or a Rune run; it guards file sequences only.
///
/// The lock is per person: one person's saves never wait on another's.
/// Invoices and time entries span people, so they share one key (`""`).
pub(crate) fn with_records_lock<T>(key: &Path, f: impl FnOnce() -> T) -> T {
    let lock = crate::tools::path_lock(key);
    let _guard = lock.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

/// Process-unique sequence for record ids (timestamps alone collide
/// when two records are created in the same millisecond).
static RECORD_SEQ: AtomicU64 = AtomicU64::new(0);

fn next_seq() -> u64 {
    RECORD_SEQ.fetch_add(1, Ordering::SeqCst)
}

pub fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// (year, month, day) for a unix-millis timestamp, UTC. The civil
/// conversion is the standard days-from-epoch algorithm; no date
/// crate needed for day-granularity records.
pub fn civil_from_millis(ms: u64) -> (i64, u32, u32) {
    let days = (ms / 86_400_000) as i64;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn date_string(ms: u64) -> String {
    let (y, m, d) = civil_from_millis(ms);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The UTC offset (minutes) in force at `unix_secs` in the zone file
/// at `path` — a minimal TZif reader (versions 1–4; only transition
/// times and ttinfo offsets are needed). Returns None on any parse
/// problem; callers fall back to UTC rather than guessing.
pub fn tz_offset_minutes_at(path: &Path, unix_secs: i64) -> Option<i64> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 44 || &data[0..4] != b"TZif" {
        return None;
    }
    let version = data[4];
    let be32 = |b: &[u8]| -> i64 {
        i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as i64
    };
    let counts = |hdr: &[u8]| -> (usize, usize, usize, usize) {
        // (timecnt, typecnt, charcnt, leapcnt) at fixed offsets in
        // the 44-byte header.
        let timecnt = be32(&hdr[32..36]) as usize;
        let typecnt = be32(&hdr[36..40]) as usize;
        let charcnt = be32(&hdr[40..44]) as usize;
        let leapcnt = be32(&hdr[28..32]) as usize;
        (timecnt, typecnt, charcnt, leapcnt)
    };
    let indicator_counts = |hdr: &[u8]| -> (usize, usize) {
        // (isutcnt, isstdcnt) — the two trailing indicator arrays of
        // a TZif block, needed to step over a v1 block exactly.
        (
            be32(&hdr[20..24]) as usize,
            be32(&hdr[24..28]) as usize,
        )
    };
    let parse_block = |start: usize, wide: bool, hdr: &[u8]| -> Option<(Vec<i64>, Vec<u8>, Vec<i64>)> {
        let (timecnt, typecnt, _charcnt, _leapcnt) = counts(hdr);
        let mut p = start;
        let mut transitions: Vec<i64> = Vec::new();
        if wide {
            for _ in 0..timecnt {
                if p + 8 > data.len() {
                    return None;
                }
                transitions.push(i64::from_be_bytes([
                    data[p], data[p + 1], data[p + 2], data[p + 3], data[p + 4], data[p + 5],
                    data[p + 6], data[p + 7],
                ]));
                p += 8;
            }
        } else {
            for _ in 0..timecnt {
                if p + 4 > data.len() {
                    return None;
                }
                transitions.push(be32(&data[p..p + 4]));
                p += 4;
            }
        }
        let mut indices: Vec<u8> = Vec::new();
        for _ in 0..timecnt {
            if p >= data.len() {
                return None;
            }
            indices.push(data[p]);
            p += 1;
        }
        let mut offsets: Vec<i64> = Vec::new();
        for _ in 0..typecnt {
            if p + 6 > data.len() {
                return None;
            }
            offsets.push(be32(&data[p..p + 4]));
            p += 6;
        }
        Some((transitions, indices, offsets))
    };

    let (transitions, indices, offsets) = if version == 0 {
        parse_block(44, false, &data[0..44])?
    } else {
        // Skip the v1 block to reach the v2 header + wide block.
        let (tc, ty, ch, lp) = counts(&data[0..44]);
        let (isut, isstd) = indicator_counts(&data[0..44]);
        let v1_len = tc * 4 + tc + ty * 6 + ch + lp * 8 + isstd + isut;
        let hdr2_start = 44 + v1_len;
        if hdr2_start + 44 > data.len() || &data[hdr2_start..hdr2_start + 4] != b"TZif" {
            return None;
        }
        parse_block(hdr2_start + 44, true, &data[hdr2_start..hdr2_start + 44])?
    };
    if offsets.is_empty() {
        return None;
    }
    // The type in force: the last transition at or before the time,
    // else the first type (pre-first-transition LMT entries are
    // close enough for day boundaries).
    let mut idx = 0usize;
    for (i, t) in transitions.iter().enumerate() {
        if *t <= unix_secs {
            idx = indices.get(i).copied().unwrap_or(0) as usize;
        } else {
            break;
        }
    }
    offsets.get(idx).map(|secs| secs / 60)
}

/// The host's local UTC offset at a moment: $TZ's zone file when it
/// names one, else /etc/localtime, else UTC. The records' "today" is
/// the person's today, not UTC's — a desk in New York flips its
/// Today River at 19:00 if UTC is used.
pub fn local_offset_minutes(ms: u64) -> i64 {
    let secs = (ms / 1000) as i64;
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(tz) = std::env::var("TZ") {
        let tz = tz.trim_start_matches(':');
        if !tz.is_empty() {
            candidates.push(std::path::PathBuf::from(tz));
            candidates.push(std::path::PathBuf::from("/usr/share/zoneinfo").join(tz));
        }
    }
    candidates.push(std::path::PathBuf::from("/etc/localtime"));
    for path in candidates {
        if let Some(off) = tz_offset_minutes_at(&path, secs) {
            return off;
        }
    }
    0
}

/// Remembers the UTC offset of the screen a person last wrote from: the
/// company's server is often in another time zone than its people.
pub fn note_person_offset(person_data_dir: &Path, minutes: i64) {
    let path = person_data_dir.join("utc-offset");
    if (-14 * 60..=14 * 60).contains(&minutes) && person_offset(person_data_dir) != Some(minutes) {
        let _ = crate::tools::atomic_write_bytes(&path, minutes.to_string().as_bytes());
    }
}

fn person_offset(person_data_dir: &Path) -> Option<i64> {
    std::fs::read_to_string(person_data_dir.join("utc-offset")).ok()?.trim().parse().ok()
}

/// The agent's calendar line: the person's day, without the clock, so the
/// prompt stays the same (and cached) all day.
pub fn today_line(person_data_dir: &Path, now_ms: u64) -> String {
    let offset = person_offset(person_data_dir).unwrap_or_else(|| local_offset_minutes(now_ms));
    let local = (now_ms as i64 + offset * 60_000).max(0) as u64;
    // 1 January 1970 was a Thursday.
    let day = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"]
        [(local / 86_400_000 % 7) as usize];
    let sign = if offset < 0 { '-' } else { '+' };
    let (h, m) = (offset.abs() / 60, offset.abs() % 60);
    // Lead times are promised in weeks, and models get weekdays wrong across a new year.
    let weeks: Vec<String> = (1..=10).map(|w| date_string(local + w * 7 * 86_400_000)).collect();
    format!(
        "Today is {day}, {} (their clock is UTC{sign}{h:02}:{m:02}). The next {day}s: {}.\n",
        date_string(local),
        weeks.join(", ")
    )
}

/// The local calendar date of a timestamp on the host's clock.
pub fn date_string_local(ms: u64) -> String {
    let offset_ms = local_offset_minutes(ms) * 60_000;
    let shifted = (ms as i64).saturating_add(offset_ms);
    date_string(shifted.max(0) as u64)
}

pub(crate) fn load_array(path: &Path, key: &str) -> Vec<Value> {
    // A missing file is a fresh store. An existing file that cannot be
    // read or parsed is corrupt: move it aside (as the clients store
    // loader does) so its bytes survive the next save.
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            crate::logging::warn(
                "ergon::store",
                &format!("ergon: {} could not be read: {e}", path.display()),
            );
            let _ = crate::backup_corrupt(path);
            return Vec::new();
        }
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let _ = crate::backup_corrupt(path);
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        let _ = crate::backup_corrupt(path);
        return Vec::new();
    };
    match v.get(key).and_then(Value::as_array) {
        Some(items) => items.clone(),
        None => {
            let _ = crate::backup_corrupt(path);
            Vec::new()
        }
    }
}

fn save_array(path: &Path, key: &str, items: &[Value]) {
    let v = json!({ key: items });
    // Callers include infallible pub fns (unit/bool/Option/counts), so
    // propagating would change their signatures and ripple beyond this
    // file; log the failure loudly instead of discarding it.
    if let Err(e) = crate::tools::atomic_write_bytes(path, v.to_string().as_bytes()) {
        crate::logging::error(
            "ergon::store",
            &format!("ergon: could not save {}: {e}", path.display()),
        );
    }
}

// ---------------------------------------------------------------------------
// Work log — every finished run, appended by the agent loop itself.
// ---------------------------------------------------------------------------

pub fn work_path(person_data_dir: &Path) -> std::path::PathBuf {
    person_data_dir.join("work.json")
}

/// Live files keep the newest entries; older ones move out in batches so
/// every append stays a small rewrite however long the company runs.
const WORK_KEEP: usize = 2_000;
const DECISIONS_KEEP: usize = 1_000;
const ARCHIVE_BATCH: usize = 500;

/// Closed work-log segments, oldest first. They are listed in `work.json`
/// itself, so a segment only counts once the trimmed log naming it is on
/// disk: a crash in between leaves an unlisted segment, rewritten later.
pub fn work_archive_paths(person_data_dir: &Path) -> Vec<PathBuf> {
    let doc = std::fs::read_to_string(work_path(person_data_dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or(Value::Null);
    doc["archive"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n.as_str())
        .filter(|n| !n.contains("..") && !n.starts_with('/'))
        .map(|n| person_data_dir.join(n))
        .collect()
}

pub fn append_work(
    cfg: &Config,
    task: &str,
    summary: &str,
    files: &[String],
    thread_id: &str,
    finished: bool,
) {
    append_entry(cfg, task, summary, files, thread_id, finished, false, None, None);
}

#[allow(clippy::too_many_arguments)]
pub fn append_work_with_usage(
    cfg: &Config,
    task: &str,
    summary: &str,
    files: &[String],
    thread_id: &str,
    finished: bool,
    engagement_id: Option<&str>,
    usage: Option<&RunUsage>,
) {
    append_entry(
        cfg,
        task,
        summary,
        files,
        thread_id,
        finished,
        false,
        engagement_id,
        usage,
    );
}

/// A run with no tool step and no written file: an answer, not work.
/// It is kept in the log, marked `answered`, and left out of the brief,
/// the graph's work nodes and the offers scan (EB2).
pub fn append_answer(cfg: &Config, task: &str, summary: &str, thread_id: &str) {
    append_entry(cfg, task, summary, &[], thread_id, true, true, None, None);
}

pub fn append_answer_with_usage(
    cfg: &Config,
    task: &str,
    summary: &str,
    thread_id: &str,
    engagement_id: Option<&str>,
    usage: Option<&RunUsage>,
) {
    append_entry(
        cfg,
        task,
        summary,
        &[],
        thread_id,
        true,
        true,
        engagement_id,
        usage,
    );
}

#[allow(clippy::too_many_arguments)]
fn append_entry(
    cfg: &Config,
    task: &str,
    summary: &str,
    files: &[String],
    thread_id: &str,
    finished: bool,
    answered: bool,
    engagement_id: Option<&str>,
    usage: Option<&RunUsage>,
) {
    // Ergon making a tool on its own is not work the person did or was done for: nothing in their log, brief or counts sees it.
    if task.starts_with(crate::proactive_offers::UNASKED) {
        return;
    }
    with_records_lock(&cfg.data_dir, || {
        let path = work_path(&cfg.data_dir);
        let mut items = load_array(&path, "entries");
        let mut entry = json!({
            "ts": now_millis(),
            "task": task,
            "summary": summary,
            "files": files,
            "thread_id": thread_id,
            "finished": finished,
            "answered": answered,
        });
        if let Some(eid) = engagement_id.map(str::trim).filter(|s| !s.is_empty()) {
            entry["engagement_id"] = json!(eid);
        }
        if let Some(u) = usage {
            entry["usage"] = u.to_json();
        }
        items.push(entry);
        let mut archive: Vec<Value> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["archive"].as_array().cloned())
            .unwrap_or_default();
        if items.len() >= WORK_KEEP + ARCHIVE_BATCH {
            let name = format!("work-archive/{:05}.json", archive.len());
            let old = json!({ "entries": &items[..ARCHIVE_BATCH] }).to_string();
            if crate::tools::atomic_write_bytes(&cfg.data_dir.join(&name), old.as_bytes()).is_ok() {
                items.drain(..ARCHIVE_BATCH);
                archive.push(json!(name));
            }
        }
        let doc = json!({ "entries": items, "archive": archive });
        let _ = crate::tools::atomic_write_bytes(&path, doc.to_string().as_bytes());
    });
}

pub fn load_work(person_data_dir: &Path) -> Vec<Value> {
    load_array(&work_path(person_data_dir), "entries")
}

// ---------------------------------------------------------------------------
// Decisions — work that arrives as a decision. Consequential actions
// (deleting) park here instead of executing; the agent can also raise
// a question for its person. Approval of a delete executes it for
// real; every resolution is recorded.
// ---------------------------------------------------------------------------

pub fn decisions_path(person_data_dir: &Path) -> std::path::PathBuf {
    person_data_dir.join("decisions.json")
}

/// Move the oldest settled decisions to `decisions-archive.jsonl`.
/// Pending ones, and approved budget gates not yet used, always stay.
/// A crash after the append only duplicates archive lines.
fn archive_settled_decisions(person_data_dir: &Path, items: &mut Vec<Value>) {
    let keep = |d: &Value| {
        d["status"] == "pending"
            || (d["kind"] == "budget_gate"
                && d["status"] == "approved"
                && d["budget_gate_consumed"].as_bool() != Some(true))
    };
    let before = items.clone();
    let mut lines = String::new();
    let mut moved = 0;
    items.retain(|d| {
        if moved >= ARCHIVE_BATCH || keep(d) {
            return true;
        }
        moved += 1;
        lines.push_str(&d.to_string());
        lines.push('\n');
        false
    });
    let appended = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(person_data_dir.join("decisions-archive.jsonl"))
        .and_then(|mut f| {
            f.write_all(lines.as_bytes())?;
            f.sync_all()
        });
    if appended.is_err() {
        // Keep everything live rather than lose settled records.
        *items = before;
    }
}

pub fn load_decisions(person_data_dir: &Path) -> Vec<Value> {
    load_array(&decisions_path(person_data_dir), "decisions")
}

/// If a pending delete decision for `rel` already exists, return its id so a
/// retrying model cannot spam duplicate pending approvals for the same file.
pub fn find_pending_delete(person_data_dir: &Path, rel: &str) -> Option<String> {
    load_decisions(person_data_dir).into_iter().find_map(|d| {
        if d["status"].as_str() == Some("pending")
            && d["kind"].as_str() == Some("delete")
            && d["path"].as_str() == Some(rel)
        {
            d["id"].as_str().map(|s| s.to_string())
        } else {
            None
        }
    })
}

pub const ORG_ESCALATION_KIND: &str = "org_escalation";

pub fn person_data_dir(root_data_dir: &Path, person_id: &str) -> PathBuf {
    if person_id == "default" || person_id.trim().is_empty() {
        root_data_dir.to_path_buf()
    } else {
        root_data_dir.join("people").join(person_id)
    }
}

fn clean_escalation_args(args: &Value) -> Value {
    let mut cleaned = args.clone();
    crate::tools::strip_server_keys(&mut cleaned);
    cleaned
}

/// Escalate a permission-denied employee request to `manager_of(requester_id)`.
/// Returns `Some((manager_id, manager_name, decision_id))` if a manager exists.
pub fn escalate_to_manager(
    root_data_dir: &Path,
    requester_id: &str,
    requester_thread_id: &str,
    denied_tool: &str,
    denied_args: &Value,
    denied_reason: &str,
) -> Option<(String, String, String)> {
    let manager_id = crate::company_org::manager_of(root_data_dir, requester_id)?;
    let root_cfg = Config {
        data_dir: root_data_dir.to_path_buf(),
        workspace_dir: root_data_dir.join("workspace"),
        memory_path: root_data_dir.join("memory.md"),
        model_base_url: String::new(),
        model_id: String::new(),
        api_key: None,
    };
    let people = crate::PeopleState::load(&root_cfg);
    let mgr_person = people.people.iter().find(|p| p.id == manager_id);
    let mgr_dir = person_data_dir(root_data_dir, &manager_id);
    if mgr_person.is_none() && !mgr_dir.exists() {
        return None;
    }
    let _ = std::fs::create_dir_all(&mgr_dir);
    let manager_name = mgr_person
        .map(|p| p.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| manager_id.clone());
    let requester_name = people
        .people
        .iter()
        .find(|p| p.id == requester_id)
        .map(|p| p.name.clone())
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| requester_id.to_string());

    let clean_args = clean_escalation_args(denied_args);
    if let Some(existing) = load_decisions(&mgr_dir).into_iter().find(|d| {
        d["status"].as_str() == Some("pending")
            && d["kind"].as_str() == Some(ORG_ESCALATION_KIND)
            && d["requester_id"].as_str() == Some(requester_id)
            && d["requester_thread_id"].as_str() == Some(requester_thread_id)
            && d["denied_tool"].as_str() == Some(denied_tool)
            && d["denied_args"] == clean_args
    }) {
        if let Some(id) = existing["id"].as_str() {
            return Some((manager_id, manager_name, id.to_string()));
        }
    }

    let summary = crate::truncate(
        &format!("{requester_name} requested {denied_tool} — needs manager approval"),
        220,
    );
    let args_preview = crate::truncate(&clean_args.to_string(), 160);
    let steps = json!([
        {"id": "who", "text": format!("Requested by {requester_name} ({requester_id})"), "later": false},
        {"id": "what", "text": format!("Action: {denied_tool} {args_preview}"), "later": false},
        {"id": "why", "text": format!("Blocked for their role: {}", crate::truncate(denied_reason, 180)), "later": false},
    ]);
    let extra = json!({
        "title": "Team request needs your approval",
        "yes": "Approve request",
        "no": "Keep denied",
        "steps": steps,
        "requester_id": requester_id,
        "requester_name": requester_name,
        "requester_thread_id": requester_thread_id,
        "manager_id": manager_id,
        "denied_tool": denied_tool,
        "denied_args": clean_args,
        "denied_reason": denied_reason,
    });
    let id = add_decision_with(&mgr_dir, ORG_ESCALATION_KIND, &summary, None, "", extra);
    Some((manager_id, manager_name, id))
}

/// Route an approval decision to `manager_of(requester_id)` when one exists,
/// falling back to `requester_id`'s own inbox otherwise. Returns `(target_person_id, decision_id)`.
pub fn route_approval_to_manager(
    root_data_dir: &Path,
    requester_id: &str,
    kind: &str,
    summary: &str,
    path: Option<&str>,
    thread_id: &str,
    mut extra: Value,
) -> (String, String) {
    let target_id = crate::company_org::manager_of(root_data_dir, requester_id)
        .filter(|mid| person_data_dir(root_data_dir, mid).exists())
        .unwrap_or_else(|| requester_id.to_string());
    let target_dir = person_data_dir(root_data_dir, &target_id);
    let target_thread = if target_id == requester_id { thread_id } else { "" };
    if target_id != requester_id {
        if let Some(obj) = extra.as_object_mut() {
            obj.entry("requester_id".to_string())
                .or_insert_with(|| json!(requester_id));
            obj.entry("requester_thread_id".to_string())
                .or_insert_with(|| json!(thread_id));
            obj.entry("manager_id".to_string())
                .or_insert_with(|| json!(target_id));
        } else {
            extra = json!({
                "requester_id": requester_id,
                "requester_thread_id": thread_id,
                "manager_id": target_id,
            });
        }
    }
    let id = add_decision_with(&target_dir, kind, summary, path, target_thread, extra);
    (target_id, id)
}

/// Execute or decline a settled `org_escalation` decision under the approving manager's
/// authority and report the result back to the requesting employee's thread.
pub fn settle_org_escalation(
    root_cfg: &Config,
    library: &std::sync::Arc<std::sync::Mutex<crate::library::Library>>,
    manager_id: &str,
    decision: &Value,
    approve: bool,
) -> Option<String> {
    if decision["kind"].as_str() != Some(ORG_ESCALATION_KIND) {
        return None;
    }
    let requester_id = decision["requester_id"].as_str().unwrap_or("").trim();
    let requester_thread_id = decision["requester_thread_id"].as_str().unwrap_or("").trim();
    let denied_tool = decision["denied_tool"].as_str().unwrap_or("").trim();
    let denied_args = &decision["denied_args"];
    let people = crate::PeopleState::load(root_cfg);
    let manager_person = people
        .people
        .iter()
        .find(|p| p.id == manager_id)
        .cloned()
        .unwrap_or(crate::Person {
            id: manager_id.to_string(),
            name: manager_id.to_string(),
            role: String::new(),
        });
    let manager_name = if manager_person.name.trim().is_empty() {
        manager_id.to_string()
    } else {
        manager_person.name.clone()
    };

    let notify_requester = |msg: &str| {
        if !requester_id.is_empty() && !requester_thread_id.is_empty() {
            let req_dir = person_data_dir(&root_cfg.data_dir, requester_id);
            let threads_path = req_dir.join("threads.json");
            let mut store = crate::Store::load(&threads_path);
            store.push(requester_thread_id, "assistant", msg);
        }
    };

    if !approve {
        notify_requester(&format!(
            "Manager {manager_name} declined your escalated request ({denied_tool}). Nothing was changed."
        ));
        return Some(format!("Denied by {manager_name} — request remains blocked."));
    }

    if denied_tool.is_empty() {
        notify_requester(&format!("Manager {manager_name} approved your request."));
        return Some(format!("Approved by {manager_name}."));
    }

    let mgr_cfg = if manager_id == "default" {
        root_cfg.clone()
    } else {
        root_cfg.person_config(&manager_person)
    };
    let _ = mgr_cfg.ensure_dirs();
    let mgr_ctx = crate::ToolCtx {
        library: library.clone(),
        root_data_dir: root_cfg.data_dir.clone(),
        person_id: manager_id.to_string(),
    };
    let mut exec_args = if denied_args.is_object() {
        denied_args.clone()
    } else {
        json!({})
    };
    if !requester_thread_id.is_empty() {
        exec_args["_thread"] = json!(requester_thread_id);
    }
    match crate::execute_tool_full(&mgr_cfg, &mgr_ctx, denied_tool, &exec_args) {
        Ok(res) => {
            let clean = crate::tripwire::redact(&res);
            notify_requester(&format!(
                "Manager {manager_name} approved your request ({denied_tool}): {}",
                crate::truncate(&clean, 400)
            ));
            Some(format!(
                "Approved by {manager_name} and completed: {}",
                crate::truncate(&clean, 240)
            ))
        }
        Err(err) => {
            let clean = crate::tripwire::redact(&err);
            notify_requester(&format!(
                "Manager {manager_name} approved your request ({denied_tool}), but it could not be completed: {clean}"
            ));
            Some(format!(
                "Approved by {manager_name}, but could not complete: {}",
                crate::truncate(&clean, 200)
            ))
        }
    }
}

pub fn add_decision(
    person_data_dir: &Path,
    kind: &str,
    summary: &str,
    path: Option<&str>,
    thread_id: &str,
) -> String {
    add_decision_with(person_data_dir, kind, summary, path, thread_id, Value::Null)
}

/// Like `add_decision`, with extra fields merged in (a tripwire alert's
/// `detail`, `severity`, `source`, or the `payload` an approval acts on).
/// The core fields always win over `extra`.
pub fn add_decision_with(
    person_data_dir: &Path,
    kind: &str,
    summary: &str,
    path: Option<&str>,
    thread_id: &str,
    extra: Value,
) -> String {
    let id = with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let ts = now_millis();
        let id = format!("d{ts}-{}", next_seq());
        let mut item = json!({});
        if let Some(obj) = extra.as_object() {
            for (k, v) in obj {
                item[k] = v.clone();
            }
        }
        for (k, v) in [
            ("id", json!(id)),
            ("ts", json!(ts)),
            ("kind", json!(kind)),
            ("summary", json!(summary)),
            ("path", json!(path)),
            ("thread_id", json!(thread_id)),
            ("status", json!("pending")),
            ("resolved_ts", Value::Null),
            ("outcome", Value::Null),
        ] {
            item[k] = v;
        }
        items.push(item);
        if items.len() >= DECISIONS_KEEP + ARCHIVE_BATCH {
            archive_settled_decisions(person_data_dir, &mut items);
        }
        save_array(&decisions_path(person_data_dir), "decisions", &items);
        id
    });
    crate::connectors::dispatch_event_webhooks(
        &infer_root_data_dir(person_data_dir),
        "decision.created",
        json!({
            "decision_id": id,
            "kind": kind,
            "summary": summary,
            "path": path,
            "thread_id": thread_id,
            "person_id": infer_person_id(person_data_dir),
        }),
    );
    id
}

pub fn coordinated_cards_path(root_data_dir: &Path) -> std::path::PathBuf {
    root_data_dir.join("company").join("coordinated_cards.json")
}

/// Create ONE coordinated decision card shared across `owners` (e.g. a cross-person chain card).
/// Stores the canonical card in `company/coordinated_cards.json` (`0600`) and mirrors the exact
/// same `id` into each owner's `decisions.json`. Settling by any owner settles it for all owners.
pub fn add_coordinated_decision(
    root_data_dir: &Path,
    owners: &[(&str, std::path::PathBuf)],
    kind: &str,
    summary: &str,
    path: Option<&str>,
    extra: Value,
) -> String {
    let ts = now_millis();
    let id = format!("dc{ts}-{}", next_seq());
    let owner_ids: Vec<&str> = owners.iter().map(|(pid, _)| *pid).collect();
    let mut item = json!({});
    if let Some(obj) = extra.as_object() {
        for (k, v) in obj {
            item[k] = v.clone();
        }
    }
    for (k, v) in [
        ("id", json!(id)),
        ("ts", json!(ts)),
        ("kind", json!(kind)),
        ("summary", json!(summary)),
        ("path", json!(path)),
        ("thread_id", json!("")),
        ("status", json!("pending")),
        ("resolved_ts", Value::Null),
        ("outcome", Value::Null),
        ("coordinated_owners", json!(owner_ids)),
    ] {
        item[k] = v;
    }

    let cpath = coordinated_cards_path(root_data_dir);
    let _ = with_records_lock(root_data_dir, || {
        let mut cards = load_array(&cpath, "cards");
        cards.push(item.clone());
        let body = json!({ "cards": cards }).to_string();
        let _ = crate::tools::atomic_write_bytes_with_mode(&cpath, body.as_bytes(), Some(0o600));
    });

    for (_pid, pdir) in owners {
        with_records_lock(pdir, || {
            let mut items = load_decisions(pdir);
            if !items.iter().any(|d| d["id"].as_str() == Some(id.as_str())) {
                items.push(item.clone());
                save_array(&decisions_path(pdir), "decisions", &items);
            }
        });
    }
    id
}

fn sync_coordinated_decision_state(
    root_data_dir: &Path,
    decision: &Value,
    status: &str,
    resolved_ts: u64,
    outcome: &str,
) {
    let Some(id) = decision["id"].as_str() else { return };
    let Some(owners) = decision["coordinated_owners"].as_array() else { return };
    let owner_ids: Vec<String> = owners
        .iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    if owner_ids.is_empty() {
        return;
    }
    let cpath = coordinated_cards_path(root_data_dir);
    with_records_lock(root_data_dir, || {
        let mut cards = load_array(&cpath, "cards");
        if let Some(c) = cards.iter_mut().find(|c| c["id"].as_str() == Some(id)) {
            c["status"] = json!(status);
            c["resolved_ts"] = json!(resolved_ts);
            c["outcome"] = json!(outcome);
            let body = json!({ "cards": cards }).to_string();
            let _ = crate::tools::atomic_write_bytes_with_mode(&cpath, body.as_bytes(), Some(0o600));
        }
    });
    for pid in owner_ids {
        let pdir = root_data_dir.join("people").join(&pid);
        if pdir.is_dir() {
            with_records_lock(&pdir, || {
                let mut items = load_decisions(&pdir);
                if let Some(d) = items.iter_mut().find(|d| d["id"].as_str() == Some(id)) {
                    d["status"] = json!(status);
                    d["resolved_ts"] = json!(resolved_ts);
                    d["outcome"] = json!(outcome);
                    save_array(&decisions_path(&pdir), "decisions", &items);
                }
            });
        }
    }
}

/// Whether this chat still has a "Would this help?" tool card nobody has answered.
pub fn has_pending_tool_offer(person_data_dir: &Path, thread_id: &str) -> bool {
    !thread_id.is_empty() && load_decisions(person_data_dir).iter().any(|d| d["status"] == "pending" && d["kind"] == "tool_offer" && d["thread_id"] == thread_id)
}

/// A newer try of the same tool replaces its earlier card, so the person sees one question per tool.
pub fn replace_pending_tool_offers(person_data_dir: &Path, tool_name: &str) {
    with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let mut changed = false;
        for d in items.iter_mut().filter(|d| d["status"] == "pending" && d["kind"] == "tool_offer" && d["tool_name"] == tool_name) {
            d["status"] = json!("expired");
            d["resolved_ts"] = json!(now_millis());
            d["outcome"] = json!("Replaced by a newer try of the same tool.");
            changed = true;
        }
        if changed {
            save_array(&decisions_path(person_data_dir), "decisions", &items);
        }
    })
}

/// A save on the person's computer that waits for their yes holds the file as it was when the agent asked. When the
/// run ends, the card gets the finished file, and goes if the agent dropped the file or asked again for the same place.
pub fn refresh_waiting_saves(cfg: &Config, thread_id: &str) -> Vec<String> {
    with_records_lock(&cfg.data_dir, || {
        let mut items = load_decisions(&cfg.data_dir);
        let mut seen = std::collections::HashSet::new();
        let (mut replaced, mut changed) = (Vec::new(), false);
        for d in items.iter_mut().rev() {
            if d["status"] != "pending" || d["kind"] != "pc_work" || d["thread_id"] != thread_id || d["payload"]["action"] != "put_file" {
                continue;
            }
            let Some(from) = d["payload"]["from"].as_str() else { continue };
            let newest = seen.insert((d["payload"]["node_id"].to_string(), d["payload"]["path"].to_string()));
            let file = crate::sandbox_path(&cfg.workspace_dir, from).ok().and_then(|p| std::fs::read(p).ok());
            match file.filter(|b| newest && b.len() <= crate::desktop_driver::MAX_FILE_BYTES) {
                Some(bytes) => {
                    let now = json!(crate::tripwire::base64_encode(&bytes));
                    changed |= d["payload"]["content_base64"] != now;
                    d["payload"]["content_base64"] = now;
                }
                None => {
                    d["status"] = json!("expired");
                    d["resolved_ts"] = json!(now_millis());
                    d["outcome"] = json!("Replaced by a newer version. Nothing was saved.");
                    replaced.extend(d["id"].as_str().map(str::to_string));
                    changed = true;
                }
            }
        }
        if changed {
            save_array(&decisions_path(&cfg.data_dir), "decisions", &items);
        }
        replaced
    })
}

/// Cards nobody answers are set aside instead of piling up: notes (brief, meeting prep) after two days,
/// requests after two weeks, and nothing they ask for is done. Security, money and review cards wait
/// for a real answer. Returns how many were set aside.
pub fn set_aside_unanswered(person_data_dir: &Path, now: u64) -> usize {
    const DAY: u64 = 86_400_000;
    const STAY: [&str; 11] = ["security_notice", "security", "phish_hold", "it_finding", "budget_gate", "checkpoint", "estimate_signoff", "estimate_question", "change_packet", "needs_review", "growth_winner"];
    with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let (mut n, mut changed) = (0, false);
        for d in items.iter_mut().filter(|d| d["status"] == "pending") {
            let kind = d["kind"].as_str().unwrap_or("");
            let note = matches!(kind, "daily_brief" | "meeting_prep");
            let age = now.saturating_sub(d["ts"].as_u64().unwrap_or(now));
            if STAY.contains(&kind) || age < if note { 2 * DAY } else { 14 * DAY } {
                continue;
            }
            d["status"] = json!("expired");
            d["resolved_ts"] = json!(now);
            d["outcome"] = json!(if note { "Old note, cleared." } else { "Nobody answered for two weeks, so this was set aside. Nothing was done." });
            n += usize::from(!note);
            changed = true;
        }
        if changed {
            save_array(&decisions_path(person_data_dir), "decisions", &items);
        }
        n
    })
}

/// Replace a settled decision's outcome text — for approvals whose
/// action runs after the settle (it needs app state the records lock
/// must not be held across, like the company library).
pub fn set_decision_outcome(person_data_dir: &Path, id: &str, outcome: &str) -> Option<Value> {
    let out = with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let idx = items.iter().position(|d| d["id"].as_str() == Some(id))?;
        items[idx]["outcome"] = json!(outcome);
        let out = items[idx].clone();
        save_array(&decisions_path(person_data_dir), "decisions", &items);
        Some(out)
    })?;
    if out["coordinated_owners"].is_array() {
        let root = infer_root_data_dir(person_data_dir);
        let status = out["status"].as_str().unwrap_or("approved");
        let rts = out["resolved_ts"].as_u64().unwrap_or_else(now_millis);
        sync_coordinated_decision_state(&root, &out, status, rts, outcome);
    }
    Some(out)
}

/// Rewrites the body of a held message before it is sent. Returns the old body.
pub fn edit_pending_draft(person_data_dir: &Path, id: &str, new_body: &str) -> Result<String, String> {
    with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let d = items.iter_mut().find(|d| d["id"].as_str() == Some(id)).ok_or("decision not found")?;
        let old = d["payload"]["body"].as_str().ok_or("this one has no message text to change")?.to_string();
        if !matches!(d["kind"].as_str(), Some("connector_delivery" | "change_packet")) || d["status"] != "pending" {
            return Err("only a message still waiting for your yes can be changed".to_string());
        }
        d["payload"]["body"] = json!(new_body);
        d["edited"] = json!(true);
        let text = d["payload"].to_string();
        let sha = crate::tripwire::sha256_hex(text.as_bytes());
        let old_sha = d["payload_sha256"].as_str().unwrap_or("").to_string();
        d["payload_preview"] = json!(crate::truncate(&text, 400));
        d["payload_sha256"] = json!(sha);
        if !old_sha.is_empty() {
            if let Some(detail) = d["detail"].as_str() {
                d["detail"] = json!(detail.replace(&old_sha, &sha));
            }
        }
        let edited = d.clone();
        save_array(&decisions_path(person_data_dir), "decisions", &items);
        Ok((old, edited))
    })
    .map(|(old, edited)| {
        // Outside the records lock: forgetting may close a waiting question.
        crate::trust::forget_recipients(person_data_dir, &edited);
        old
    })
}

/// "Not now": the question stays open, but is not put in front of the person again until `until_ms`. Not an answer.
pub fn snooze_decision(person_data_dir: &Path, id: &str, until_ms: u64) -> bool {
    with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        let Some(d) = items.iter_mut().find(|d| d["id"] == id && d["status"] == "pending") else { return false };
        d["snoozed_until"] = json!(until_ms);
        save_array(&decisions_path(person_data_dir), "decisions", &items);
        true
    })
}

pub fn expire_decision(person_data_dir: &Path, id: &str, why: &str) {
    with_records_lock(person_data_dir, || {
        let mut items = load_decisions(person_data_dir);
        if let Some(d) = items.iter_mut().find(|d| d["id"] == id && d["status"] == "pending") {
            d["status"] = json!("expired");
            d["resolved_ts"] = json!(now_millis());
            d["outcome"] = json!(why);
            save_array(&decisions_path(person_data_dir), "decisions", &items);
        }
    })
}

/// Resolve a pending decision. For an approved delete, the file is
/// deleted for real through the sandbox; the outcome string says
/// exactly what happened (including when the file was already gone).
/// Returns the outcome, or an error when the decision is unknown or
/// already resolved.
pub fn resolve_decision(
    cfg: &Config,
    id: &str,
    approve: bool,
) -> Result<(Value, String), String> {
    // The whole settle sequence — read, check pending, execute,
    // record — runs under the records lock: two approvals racing
    // must not both execute. Network-bound connector deliveries
    // transition state atomically under the lock and execute right
    // after releasing it.
    let (decision, outcome, kind) = with_records_lock(&cfg.data_dir, || {
        let path = decisions_path(&cfg.data_dir);
        let mut items = load_decisions(&cfg.data_dir);
        let idx = items
            .iter()
            .position(|d| d["id"].as_str() == Some(id))
            .ok_or_else(|| "decision not found".to_string())?;
        if items[idx]["status"].as_str() != Some("pending") {
            return Err("that decision was already settled".to_string());
        }
        let kind = items[idx]["kind"].as_str().unwrap_or("").to_string();
        let target = items[idx]["path"].as_str().map(|s| s.to_string());
        let outcome = if !approve {
            if kind == "connector_delivery" {
                "You said no, so it was not sent.".to_string()
            } else if kind == "budget_gate" {
                "You said no — the budget limit stays in place.".to_string()
            } else {
                "You said no — nothing was done.".to_string()
            }
        } else if kind == "delete" {
            match target.as_deref() {
                // The FINAL component is not resolved: approving
                // "delete link.txt" deletes the link the person
                // named — never the file it points at. (Resolving it
                // deleted the target and reported the link's name:
                // the one consequential gate doing the wrong
                // irreversible thing. move_file already had this
                // right; delete now matches it.)
                Some(rel) => match sandbox_path_resolving(&cfg.workspace_dir, rel, false) {
                    Ok(full) => {
                        if let Ok(md) = full.symlink_metadata() {
                            if !md.file_type().is_symlink() && md.is_file() {
                                let _ = crate::file_history::record_revision(
                                    &cfg.data_dir,
                                    &cfg.workspace_dir,
                                    rel,
                                    "delete",
                                );
                            }
                            match std::fs::remove_file(&full) {
                                Ok(()) => format!("Approved and done: {rel} was deleted."),
                                Err(e) => format!("Approved, but deleting {rel} failed: {e}"),
                            }
                        } else {
                            format!(
                                "Approved: {rel} was already gone, so nothing needed deleting."
                            )
                        }
                    }
                    Err(e) => format!("Approved, but the path is not deletable: {e}"),
                },
                None => "Approved.".to_string(),
            }
        } else if kind == "connector_delivery" {
            "Approved — executing outbound delivery...".to_string()
        } else if kind == "budget_gate" {
            "Approved — the budget limit is lifted for the next run."
                .to_string()
        } else {
            "Approved.".to_string()
        };
        items[idx]["status"] = json!(if approve { "approved" } else { "denied" });
        items[idx]["resolved_ts"] = json!(now_millis());
        items[idx]["outcome"] = json!(outcome);
        if kind == "budget_gate" && approve {
            items[idx]["budget_gate_consumed"] = json!(false);
        }
        let decision = items[idx].clone();
        save_array(&path, "decisions", &items);
        Ok((decision, outcome, kind))
    })?;

    // Every yes and no passes through here, so this is where trust is earned and lost.
    crate::trust::note(&cfg.data_dir, &decision, approve);
    if decision["coordinated_owners"].is_array() {
        let root = infer_root_data_dir(&cfg.data_dir);
        let status = decision["status"].as_str().unwrap_or(if approve { "approved" } else { "denied" });
        let rts = decision["resolved_ts"].as_u64().unwrap_or_else(now_millis);
        sync_coordinated_decision_state(&root, &decision, status, rts, &outcome);
    }

    if kind == "connector_delivery" {
        if approve {
            let final_outcome = crate::connectors::settle_delivery_decision(cfg, &decision);
            let updated =
                set_decision_outcome(&cfg.data_dir, id, &final_outcome).unwrap_or(decision);
            return Ok((updated, final_outcome));
        } else {
            crate::connectors::record_denied_delivery(cfg, &decision);
        }
    }
    if kind == "growth_winner" && approve {
        let root = infer_root_data_dir(&cfg.data_dir);
        let who = infer_person_id(&cfg.data_dir);
        let done = match crate::growth_engine::approve_winner(&root, decision["experiment_id"].as_str().unwrap_or(""), &who) {
            Ok(e) => format!("Approved: \"{}\" is now in the company playbook.", e.title),
            Err(e) => format!("Approved, but it could not be added to the playbook: {e}"),
        };
        let updated = set_decision_outcome(&cfg.data_dir, id, &done).unwrap_or(decision);
        return Ok((updated, done));
    }
    if kind == "helper_stuck" {
        let done = crate::swarm::scheduler::settle_stuck(cfg, &infer_root_data_dir(&cfg.data_dir), &infer_person_id(&cfg.data_dir), &decision, approve);
        let updated = set_decision_outcome(&cfg.data_dir, id, &done).unwrap_or(decision);
        return Ok((updated, done));
    }
    Ok((decision, outcome))
}

// ---------------------------------------------------------------------------
// Offers — the agent noticing repeated work and offering to take it
// over. Generation is deterministic over the work log: no model is
// involved, so offers are provable offline and never invented.
// ---------------------------------------------------------------------------

pub fn offers_path(person_data_dir: &Path) -> std::path::PathBuf {
    person_data_dir.join("offers.json")
}

pub fn load_offers(person_data_dir: &Path) -> Vec<Value> {
    load_array(&offers_path(person_data_dir), "offers")
}

const STOPWORDS: [&str; 16] = [
    "the", "a", "an", "my", "please", "into", "and", "of", "to", "for", "me", "in", "on", "with",
    "from", "this",
];

/// A stable pattern key for a task: its first two significant words.
/// "Draft email to landlord", "Draft email to bank" and "Draft email
/// to boss" share the key "draft email" — the same kind of work with
/// a varying object. Grouping on the object too (a three-word key)
/// meant that family could never earn an offer. A task with fewer
/// than two significant words gets no key: a lone verb would group
/// unrelated work.
pub(crate) fn pattern_key(task: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    for w in task.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if w.is_empty() || STOPWORDS.contains(&w) {
            continue;
        }
        words.push(w.to_string());
        if words.len() == 2 {
            break;
        }
    }
    if words.len() < 2 {
        return String::new();
    }
    words.join(" ")
}

/// Scan the work log and create any offers that are newly earned.
/// An offer key that already exists in ANY state (pending, accepted,
/// dismissed) is never offered again — a no is a no. Only FINISHED
/// work earns offers, and re-running an existing app does not count:
/// an app's own template in the log is the app being used, not a new
/// repeated request (counting it offered an app of an app run).
pub fn refresh_offers(cfg: &Config, _suite: &Suite, library: &Library) -> Vec<Value> {
    with_records_lock(&cfg.data_dir, || {
        let work_all = load_work(&cfg.data_dir);
        // The scan is over recent work only — the log grows forever,
        // and a pattern from a year ago is not a live habit.
        let work: Vec<&Value> = work_all
            .iter()
            .rev()
            .take(500)
            .filter(|e| e["finished"].as_bool() != Some(false))
            .filter(|e| e["answered"].as_bool() != Some(true))
            // A job that makes a file is the housekeeping look's to turn into a tool; one-tap apps are for jobs with no file.
            .filter(|e| e["files"].as_array().is_none_or(|f| f.is_empty()))
            .collect();
        let app_templates: Vec<&str> = library
            .items
            .iter()
            .filter(|i| i.kind == "app" && !i.template.is_empty())
            .map(|i| i.template.as_str())
            .collect();
        let mut offers = load_offers(&cfg.data_dir);
        let known: Vec<String> = offers
            .iter()
            .filter_map(|o| o["key"].as_str().map(|s| s.to_string()))
            .collect();
        let mut changed = false;
        let ts = now_millis();

        // Rule 1: the same kind of task finished three or more times.
        let mut groups: Vec<(String, Vec<&Value>)> = Vec::new();
        for entry in &work {
            let task = entry["task"].as_str().unwrap_or("");
            if app_templates.contains(&task) {
                continue;
            }
            let key = pattern_key(task);
            if key.is_empty() {
                continue;
            }
            match groups.iter_mut().find(|(k, _)| *k == key) {
                Some((_, entries)) => entries.push(entry),
                None => groups.push((key, vec![entry])),
            }
        }
        for (key, entries) in &groups {
            if entries.len() >= 3 && !known.contains(key) {
                let sample = entries
                    .first()
                    .and_then(|e| e["task"].as_str())
                    .unwrap_or("")
                    .to_string();
                offers.push(json!({
                    "id": format!("o{ts}-{}", next_seq()),
                    "ts": ts,
                    "kind": "repeat_task",
                    "key": key,
                    "title": format!("You often ask for this: \"{}\"", truncate(&sample, 80)),
                    "detail": format!(
                        "It has come up {} times. Turn it into a one-tap app in your suite, so next time it is one tap instead of a typed request?",
                        entries.len()
                    ),
                    "template": sample,
                    "status": "pending",
                }));
                changed = true;
            }
        }

        if changed {
            save_array(&offers_path(&cfg.data_dir), "offers", &offers);
        }
        offers
    })
}

pub fn set_offer_status(person_data_dir: &Path, id: &str, status: &str) -> Result<Value, String> {
    with_records_lock(person_data_dir, || {
        let mut offers = load_offers(person_data_dir);
        let idx = offers
            .iter()
            .position(|o| o["id"].as_str() == Some(id))
            .ok_or_else(|| "offer not found".to_string())?;
        if offers[idx]["status"].as_str() != Some("pending") {
            return Err("that offer was already settled".to_string());
        }
        offers[idx]["status"] = json!(status);
        let offer = offers[idx].clone();
        save_array(&offers_path(person_data_dir), "offers", &offers);
        Ok(offer)
    })
}

// ---------------------------------------------------------------------------
// Brief, today, graph — assemblies over the real stores.
// ---------------------------------------------------------------------------

/// What a settled outbound delivery says in plain words, and whether it really went out.
pub fn delivery_view(outcome: &str) -> (bool, String) {
    if outcome.starts_with("Approved and delivered") {
        return (true, format!("{}.", outcome.replace("Approved and delivered via", "Sent via").split(" (HTTP").next().unwrap_or("Sent").trim_end_matches('.')));
    }
    let why = outcome.split_once(": ").map_or(outcome, |(_, r)| r);
    let why = if why.contains("status 5") || why.contains("status 4") { "the mail server refused it" } else { why.trim_end_matches('.') };
    (false, format!("It was not sent: {why}."))
}

/// The morning brief: what the agent finished recently, what is
/// waiting on the person, and what it learned. Assembled from the
/// stores; empty sections say so plainly rather than being padded.
pub fn build_brief(cfg: &Config, person_name: &str, suite: &Suite, library: &Library) -> Value {
    let now = now_millis();
    let today = date_string_local(now);
    let work = load_work(&cfg.data_dir);
    let decisions = load_decisions(&cfg.data_dir);
    // A run that parked a decision ended, but its job waits on the person: not finished until the
    // decision is settled. That job is the first to end in its chat after the question was put;
    // holding the whole chat instead hid everything behind one forgotten yes.
    // A job whose yes was answered No did not happen, so it is not "done for you" either.
    let waiting: Vec<usize> = decisions
        .iter()
        .filter(|d| matches!(d["status"].as_str(), Some("pending" | "denied")) || (d["kind"] == "connector_delivery" && d["status"] == "approved" && !delivery_view(d["outcome"].as_str().unwrap_or("")).0))
        .filter_map(|d| {
            let thread = d["thread_id"].as_str().filter(|t| !t.is_empty())?;
            let asked = d["ts"].as_u64().unwrap_or(0);
            work.iter().position(|e| e["thread_id"] == thread && e["ts"].as_u64().unwrap_or(0) >= asked)
        })
        .collect();
    let answered_runs: Vec<(Value, u64, String)> = decisions
        .iter()
        .filter(|d| d["status"].as_str() == Some("approved") && !d["outcome"].as_str().unwrap_or("").trim().is_empty())
        .filter_map(|d| {
            let thread = d["thread_id"].as_str().filter(|t| !t.is_empty())?;
            let asked = d["ts"].as_u64().unwrap_or(0);
            let e = work.iter().find(|e| e["thread_id"] == thread && e["ts"].as_u64().unwrap_or(0) >= asked)?;
            let outcome = d["outcome"].as_str()?.trim();
            Some((e["thread_id"].clone(), e["ts"].as_u64().unwrap_or(0), if d["kind"] == "connector_delivery" { delivery_view(outcome).1 } else { outcome.to_string() }))
        })
        .collect();
    // Only finished work counts as finished in the brief — a run
    // that stopped early is visible in Today, not celebrated here.
    let recent: Vec<&Value> = work
        .iter()
        .enumerate()
        .filter(|(i, _)| !waiting.contains(i))
        .map(|(_, e)| e)
        .filter(|e| e["finished"].as_bool() != Some(false))
        .filter(|e| e["answered"].as_bool() != Some(true))
        .filter(|e| now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) <= 48 * 3_600_000)
        .collect();
    let quality_bars = crate::quality_bar::load_quality_bars(&cfg.data_dir);
    let finished: Vec<Value> = recent
        .iter()
        .rev()
        .take(8)
        .map(|e| {
            let task_str = e["task"].as_str().unwrap_or("");
            // The run that asked for a yes wrote its line while the yes was open: once answered, the line is what the record says happened.
            let said = answered_runs.iter().find(|(thread, ts, _)| *thread == e["thread_id"] && *ts == e["ts"].as_u64().unwrap_or(0)).map_or_else(|| e["summary"].clone(), |(_, _, outcome)| json!(outcome));
            let fam = crate::quality_bar::task_family_key(task_str);
            let mut item = json!({
                "date": date_string_local(e["ts"].as_u64().unwrap_or(0)),
                "task": e["task"],
                "summary": said,
                "files": e["files"],
                "thread_id": e["thread_id"],
                "ts": e["ts"],
            });
            if let Some(bar) = quality_bars.iter().find(|b| b.task_family == fam) {
                let latest_score = bar
                    .runs
                    .iter()
                    .rev()
                    .find(|r| r.summary == e["summary"].as_str().unwrap_or(""))
                    .or_else(|| bar.runs.last())
                    .map(|r| r.score)
                    .unwrap_or(bar.best_score);
                item["quality_bar"] = json!({
                    "task_family": bar.task_family,
                    "label": bar.label,
                    "status": bar.status,
                    "score": latest_score,
                    "best_score": bar.best_score,
                    "criteria": bar.criteria,
                    "accepted_recipe": bar.accepted_recipe,
                });
            }
            item
        })
        .collect();
    let mut qb_sorted = quality_bars;
    qb_sorted.sort_by(|a, b| b.updated_ms.cmp(&a.updated_ms));
    let quality_bars_summary: Vec<Value> = qb_sorted
        .into_iter()
        .take(12)
        .map(|b| {
            let latest_score = b.runs.last().map(|r| r.score).unwrap_or(0.0);
            json!({
                "task_family": b.task_family,
                "label": b.label,
                "status": b.status,
                "latest_score": latest_score,
                "best_score": b.best_score,
                "runs_count": b.runs.len(),
                "criteria": b.criteria,
                "accepted_run_id": b.accepted_run_id,
                "accepted_recipe": b.accepted_recipe,
                "updated_ms": b.updated_ms,
            })
        })
        .collect();
    // Runs that stopped early in the same window: not celebrated as finished, but listed so the person can pick them up.
    let stopped: Vec<Value> = work
        .iter()
        .filter(|e| e["finished"].as_bool() == Some(false))
        .filter(|e| now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) <= 48 * 3_600_000)
        .rev()
        .take(5)
        .map(|e| json!({ "task": e["task"], "summary": e["summary"], "thread_id": e["thread_id"], "ts": e["ts"] }))
        .collect();
    let pending_decisions: Vec<Value> = decisions
        .iter()
        .filter(|d| d["status"].as_str() == Some("pending"))
        .map(|d| json!({"id": d["id"], "kind": d["kind"], "summary": d["summary"], "steps": d["steps"], "title": d["title"], "yes": d["yes"], "no": d["no"], "hold": d["hold"], "draft": d["payload"]["body"], "detail": d["detail"], "path": d["path"], "thread_id": d["thread_id"], "input_mode": d["input_mode"], "choices": d["choices"], "group": crate::approval_groups::key(d), "preview_url": d["preview_url"]}))
        .collect();
    let offers = load_offers(&cfg.data_dir);
    let pending_offers: Vec<Value> = offers
        .iter()
        .filter(|o| o["status"].as_str() == Some("pending"))
        .map(|o| json!({"id": o["id"], "title": o["title"], "detail": o["detail"]}))
        .collect();
    let memory = cfg.read_memory();
    let learned: Vec<String> = crate::standing_preferences(&memory)
        .into_iter()
        .rev()
        .take(5)
        .collect();
    json!({
        "date": today,
        "person": person_name,
        "headline": if recent.is_empty() {
            "Nothing finished in the last two days — the desk is clear.".to_string()
        } else {
            format!("{} job{} finished in the last two days.", recent.len(), if recent.len() == 1 { "" } else { "s" })
        },
        "finished": finished,
        "stopped": stopped,
        "pending_decisions": pending_decisions,
        "pending_offers": pending_offers,
        "learned_recently": learned,
        "learning": crate::desk_learning::stats(&cfg.data_dir),
        "quality_bars": quality_bars_summary,
        // Resolved count: a suite entry whose library item is gone
        // is a ghost and must not inflate the brief (the suite API
        // already hides it).
        "suite_size": suite.resolved(library).len(),
        "library_size": library.items.len(),
    })
}

/// Today's stream for the Today River face: work finished, decisions
/// raised and settled, offers made — one chronological list.
pub fn build_today(cfg: &Config) -> Value {
    let now = now_millis();
    let today = date_string_local(now);
    let mut events: Vec<Value> = Vec::new();
    for e in load_work(&cfg.data_dir) {
        let ts = e["ts"].as_u64().unwrap_or(0);
        if date_string_local(ts) == today {
            events.push(json!({
                "ts": ts, "kind": "work",
                "title": e["task"], "detail": e["summary"], "files": e["files"],
            }));
        }
    }
    for d in load_decisions(&cfg.data_dir) {
        let ts = d["ts"].as_u64().unwrap_or(0);
        if date_string_local(ts) == today {
            let what = match d["kind"].as_str().unwrap_or("") {
                "delete" => "a deletion",
                "question" => "a question",
                "security" | "security_notice" => "a security alert",
                "allow_host" => "an address to allow",
                "memory_note" => "a memory note",
                "publish_skill" => "a library skill",
                "budget_gate" => "a budget limit",
                "org_escalation" => "a team escalation",
                _ => "a decision",
            };
            events.push(json!({
                "ts": ts, "kind": "decision",
                "title": d["summary"], "detail": format!("Waiting on you ({what})"),
            }));
        }
        if let Some(rts) = d["resolved_ts"].as_u64() {
            if date_string_local(rts) == today {
                events.push(json!({
                    "ts": rts, "kind": "decision_settled",
                    "title": d["summary"], "detail": d["outcome"],
                }));
            }
        }
    }
    for o in load_offers(&cfg.data_dir) {
        let ts = o["ts"].as_u64().unwrap_or(0);
        if date_string_local(ts) == today {
            events.push(json!({
                "ts": ts, "kind": "offer",
                "title": o["title"], "detail": o["detail"],
            }));
        }
    }
    events.sort_by_key(|e| e["ts"].as_u64().unwrap_or(0));
    events.reverse();
    json!({ "date": today, "events": events })
}

/// The work graph: people, their recent finished work, the files it
/// produced, and the suite items they carry. Real stores only.
pub fn build_graph(people: &[crate::Person], root: &Config, library: &Library) -> Value {
    let mut nodes: Vec<Value> = Vec::new();
    let mut edges: Vec<Value> = Vec::new();
    for person in people {
        let pcfg = root.person_config(person);
        let pid = format!("person:{}", person.id);
        nodes.push(json!({
            "id": pid, "kind": "person",
            "label": if person.role.is_empty() { person.name.clone() } else { format!("{} — {}", person.name, person.role) },
        }));
        let suite = crate::library::load_suite(&pcfg.data_dir);
        for item_id in &suite.installed {
            let iid = format!("item:{item_id}");
            // No node, no edge: a suite entry whose library item is
            // gone must not leave an edge pointing at nothing.
            if library.get(item_id).is_none() {
                continue;
            }
            if !nodes.iter().any(|n| n["id"] == json!(iid)) {
                let item = library.get(item_id).expect("checked above");
                nodes.push(json!({
                    "id": iid, "kind": "item",
                    "label": item.name, "detail": item.kind,
                }));
            }
            edges.push(json!({"from": pid, "to": iid, "kind": "carries"}));
        }
        let work: Vec<Value> = load_work(&pcfg.data_dir)
            .into_iter()
            .filter(|e| e["answered"].as_bool() != Some(true))
            .collect();
        for (n, e) in work.iter().rev().take(12).enumerate() {
            let wid = format!("work:{}:{}", person.id, n);
            nodes.push(json!({
                "id": wid, "kind": "work",
                "label": truncate(e["task"].as_str().unwrap_or(""), 60),
                "detail": date_string_local(e["ts"].as_u64().unwrap_or(0)),
            }));
            edges.push(json!({"from": pid, "to": wid, "kind": "finished"}));
            if let Some(files) = e["files"].as_array() {
                for f in files {
                    if let Some(fname) = f.as_str() {
                        let fid = format!("file:{}:{fname}", person.id);
                        if !nodes.iter().any(|nd| nd["id"] == json!(fid)) {
                            nodes.push(json!({
                                "id": fid, "kind": "file", "label": fname,
                            }));
                        }
                        edges.push(json!({"from": wid, "to": fid, "kind": "produced"}));
                    }
                }
            }
        }
    }
    json!({ "nodes": nodes, "edges": edges })
}

// ---------------------------------------------------------------------------
// Clients, Engagements, Model Pricing, Usage Ledger & Metering Summary (v0.33)
// ---------------------------------------------------------------------------

fn with_clients_lock<T>(root_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(clients_path(root_data_dir));
    f()
}

pub fn round_usd_8(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scaled = v * 100_000_000.0;
    let out = if scaled.is_finite() {
        scaled.round() / 100_000_000.0
    } else {
        v
    };
    if out == 0.0 { 0.0 } else { out }
}

pub fn round_4(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scaled = v * 10_000.0;
    let out = if scaled.is_finite() {
        scaled.round() / 10_000.0
    } else {
        v
    };
    if out == 0.0 { 0.0 } else { out }
}

pub fn round_2(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let scaled = v * 100.0;
    let out = if scaled.is_finite() {
        scaled.round() / 100.0
    } else {
        v
    };
    if out == 0.0 { 0.0 } else { out }
}

fn clean_non_neg_f64(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        0.0
    }
}

fn saturating_add_non_neg_f64(a: f64, b: f64, round_fn: fn(f64) -> f64) -> f64 {
    let ca = clean_non_neg_f64(a);
    let cb = clean_non_neg_f64(b);
    let sum = ca + cb;
    if sum.is_finite() {
        round_fn(sum)
    } else {
        round_fn(ca.max(cb))
    }
}

fn clean_single_line(s: &str, cap: usize) -> String {
    let flat: String = s
        .replace(['\r', '\n'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    flat.chars().take(cap).collect()
}

pub fn infer_root_data_dir(person_data_dir: &Path) -> PathBuf {
    if let Some(parent) = person_data_dir.parent() {
        if parent.file_name().and_then(|s| s.to_str()) == Some("people") {
            if let Some(root) = parent.parent() {
                return root.to_path_buf();
            }
        }
    }
    person_data_dir.to_path_buf()
}

pub fn infer_person_id(person_data_dir: &Path) -> String {
    if let Some(parent) = person_data_dir.parent() {
        if parent.file_name().and_then(|s| s.to_str()) == Some("people") {
            if let Some(name) = person_data_dir.file_name().and_then(|s| s.to_str()) {
                if crate::valid_person_id(name) {
                    return name.to_string();
                }
            }
        }
    }
    "default".to_string()
}

fn clean_multiline_md(s: &str, cap: usize) -> String {
    let cleaned: String = s
        .replace('\0', "")
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    cleaned.trim().chars().take(cap).collect()
}

pub fn normalize_workspace_prefix(raw: &str) -> Result<String, (u16, String)> {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.len() > 180 {
        return Err((400, "workspace_prefix is too long (max 180 chars)".to_string()));
    }
    if trimmed.contains('\0')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.chars().any(|c| c.is_control())
        || trimmed.to_ascii_lowercase().contains("%2e%2e")
    {
        return Err((400, "workspace_prefix contains invalid path characters".to_string()));
    }
    let mut segs: Vec<&str> = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.starts_with('.') {
            return Err((
                400,
                "workspace_prefix cannot contain empty, '.', '..', or hidden segments".to_string(),
            ));
        }
        segs.push(seg);
    }
    Ok(segs.join("/"))
}

pub fn path_matches_prefix(rel_path: &str, prefix: &str) -> bool {
    let pfx = prefix.trim().trim_matches('/');
    if pfx.is_empty() {
        return false;
    }
    let rel = rel_path.trim().trim_start_matches("./").trim_end_matches('/');
    rel == pfx || rel.starts_with(&format!("{pfx}/"))
}

pub fn valid_entity_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

const MAX_FINITE_BUDGET_OR_RATE: f64 = 1_000_000_000.0;

fn non_neg_f64(v: &Value, default: f64, field: &str) -> Result<f64, (u16, String)> {
    if v.is_null() {
        return Ok(if default == 0.0 { 0.0 } else { default });
    }
    let Some(n) = v.as_f64() else {
        return Err((400, format!("{field} must be a finite non-negative number")));
    };
    if !n.is_finite() || n < 0.0 {
        return Err((400, format!("{field} must be a finite non-negative number")));
    }
    if n > MAX_FINITE_BUDGET_OR_RATE {
        return Err((400, format!("{field} exceeds maximum supported value")));
    }
    Ok(if n == 0.0 { 0.0 } else { n })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientContact {
    pub name: String,
    pub email: String,
    pub role: String,
    pub phone: String,
    pub primary: bool,
}

impl ClientContact {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "email": self.email,
            "role": self.role,
            "phone": self.phone,
            "primary": self.primary,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        if !v.is_object() {
            return None;
        }
        let name = clean_single_line(v["name"].as_str().unwrap_or(""), 120);
        let email = clean_single_line(v["email"].as_str().unwrap_or(""), 160);
        if name.is_empty() && email.is_empty() {
            return None;
        }
        Some(Self {
            name,
            email,
            role: clean_single_line(v["role"].as_str().unwrap_or(""), 120),
            phone: clean_single_line(v["phone"].as_str().unwrap_or(""), 64),
            primary: v["primary"]
                .as_bool()
                .or_else(|| v["is_primary"].as_bool())
                .unwrap_or(false),
        })
    }
}

fn parse_contacts_field(v: &Value) -> Result<Vec<ClientContact>, (u16, String)> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = v.as_array() else {
        return Err((400, "contacts must be an array".to_string()));
    };
    let mut out = Vec::new();
    for item in arr.iter().take(32) {
        if let Some(c) = ClientContact::from_json(item) {
            out.push(c);
        }
    }
    Ok(out)
}

fn parse_tax_rate_pct(v: &Value, default: f64) -> Result<f64, (u16, String)> {
    if v.is_null() {
        return Ok(default);
    }
    let Some(n) = v.as_f64() else {
        return Err((400, "tax_rate_pct must be a finite number between 0 and 100".to_string()));
    };
    if !n.is_finite() || !(0.0..=100.0).contains(&n) {
        return Err((400, "tax_rate_pct must be between 0 and 100".to_string()));
    }
    Ok(if n == 0.0 { 0.0 } else { round_4(n) })
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClientRecord {
    pub id: String,
    pub name: String,
    pub brand_header: String,
    pub billing_currency: String,
    pub default_rate_usd: f64,
    pub contacts: Vec<ClientContact>,
    pub notes_md: String,
    pub tax_rate_pct: f64,
    pub payment_terms: String,
    pub owner_person_id: Option<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl ClientRecord {
    pub fn primary_contact(&self) -> Option<&ClientContact> {
        self.contacts
            .iter()
            .find(|c| c.primary)
            .or_else(|| self.contacts.first())
    }

    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "id": self.id,
            "name": self.name,
            "brand_header": self.brand_header,
            "billing_currency": self.billing_currency,
            "default_rate_usd": round_4(self.default_rate_usd),
            "contacts": self.contacts.iter().map(ClientContact::to_json).collect::<Vec<_>>(),
            "notes_md": self.notes_md,
            "tax_rate_pct": round_4(self.tax_rate_pct),
            "payment_terms": self.payment_terms,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        });
        if let Some(ref owner) = self.owner_person_id {
            v["owner_person_id"] = json!(owner);
        }
        v
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        if !valid_entity_id(&id) {
            return None;
        }
        let name = clean_single_line(v["name"].as_str().unwrap_or(""), 120);
        if name.is_empty() {
            return None;
        }
        let contacts = v["contacts"]
            .as_array()
            .map(|arr| arr.iter().filter_map(ClientContact::from_json).take(32).collect())
            .unwrap_or_default();
        let payment_terms = match v.get("payment_terms").and_then(|x| x.as_str()) {
            Some(s) => clean_single_line(s, 120),
            None => "Net 30".to_string(),
        };
        let owner_person_id = v["owner_person_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && crate::valid_person_id(s))
            .map(String::from);
        Some(Self {
            id,
            name,
            brand_header: clean_single_line(v["brand_header"].as_str().unwrap_or(""), 240),
            billing_currency: clean_single_line(
                v["billing_currency"].as_str().unwrap_or("USD"),
                12,
            )
            .to_ascii_uppercase(),
            default_rate_usd: v["default_rate_usd"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            contacts,
            notes_md: clean_multiline_md(v["notes_md"].as_str().unwrap_or(""), 16_384),
            tax_rate_pct: v["tax_rate_pct"]
                .as_f64()
                .filter(|n| n.is_finite() && (0.0..=100.0).contains(n))
                .unwrap_or(0.0),
            payment_terms,
            owner_person_id,
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn parse_sow_rules_field(v: &Value) -> Result<Vec<String>, (u16, String)> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = v.as_array() else {
        return Err((400, "sow_rules must be an array of strings".to_string()));
    };
    let mut out = Vec::new();
    for item in arr.iter().take(50) {
        let s = item.as_str().map(|r| clean_single_line(r, 400)).unwrap_or_default();
        if !s.is_empty() {
            out.push(s);
        }
    }
    Ok(out)
}

fn normalize_rollover_mode_field(v: &Value) -> Result<String, (u16, String)> {
    if v.is_null() {
        return Ok("none".to_string());
    }
    let Some(raw) = v.as_str() else {
        return Err((400, "rollover_mode must be 'none' or 'carry_hours'".to_string()));
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "none" => Ok("none".to_string()),
        "carry_hours" | "carry" => Ok("carry_hours".to_string()),
        _ => Err((400, "rollover_mode must be 'none' or 'carry_hours'".to_string())),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EngagementRecord {
    pub id: String,
    pub client_id: String,
    pub person_id: String,
    pub name: String,
    pub retainer_hours: f64,
    pub retainer_budget_usd: f64,
    pub hourly_rate_usd: f64,
    pub period: String,
    pub status: String,
    pub workspace_prefix: String,
    pub sow_rules: Vec<String>,
    pub rollover_mode: String,
    pub period_start_ms: Option<u64>,
    pub period_end_ms: Option<u64>,
    pub archived_ms: Option<u64>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl EngagementRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "client_id": self.client_id,
            "person_id": self.person_id,
            "name": self.name,
            "retainer_hours": round_4(self.retainer_hours),
            "retainer_budget_usd": round_4(self.retainer_budget_usd),
            "hourly_rate_usd": round_4(self.hourly_rate_usd),
            "period": self.period,
            "status": self.status,
            "workspace_prefix": self.workspace_prefix,
            "sow_rules": self.sow_rules,
            "rollover_mode": self.rollover_mode,
            "period_start_ms": self.period_start_ms,
            "period_end_ms": self.period_end_ms,
            "archived_ms": self.archived_ms,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let client_id = v["client_id"].as_str()?.trim().to_string();
        if !valid_entity_id(&id) || !valid_entity_id(&client_id) {
            return None;
        }
        let name = clean_single_line(v["name"].as_str().unwrap_or(""), 120);
        if name.is_empty() {
            return None;
        }
        let person_id = v["person_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| crate::valid_person_id(s))
            .unwrap_or("default")
            .to_string();
        let workspace_prefix = normalize_workspace_prefix(v["workspace_prefix"].as_str().unwrap_or(""))
            .unwrap_or_default();
        let sow_rules = v["sow_rules"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| clean_single_line(s, 400)))
                    .filter(|s| !s.is_empty())
                    .take(50)
                    .collect()
            })
            .unwrap_or_default();
        let rollover_mode = match v["rollover_mode"].as_str().unwrap_or("none").trim().to_ascii_lowercase().as_str() {
            "carry_hours" | "carry" => "carry_hours".to_string(),
            _ => "none".to_string(),
        };
        Some(Self {
            id,
            client_id,
            person_id,
            name,
            retainer_hours: v["retainer_hours"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            retainer_budget_usd: v["retainer_budget_usd"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            hourly_rate_usd: v["hourly_rate_usd"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            period: clean_single_line(v["period"].as_str().unwrap_or("monthly"), 32),
            status: clean_single_line(v["status"].as_str().unwrap_or("active"), 32),
            workspace_prefix,
            sow_rules,
            rollover_mode,
            period_start_ms: v["period_start_ms"].as_u64(),
            period_end_ms: v["period_end_ms"].as_u64(),
            archived_ms: v["archived_ms"].as_u64(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClientsStore {
    pub clients: Vec<ClientRecord>,
    pub engagements: Vec<EngagementRecord>,
    pub active_engagement_by_person: HashMap<String, String>,
}

impl ClientsStore {
    pub fn to_json(&self) -> Value {
        json!({
            "clients": self.clients.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
            "engagements": self.engagements.iter().map(|e| e.to_json()).collect::<Vec<_>>(),
            "active_engagement_by_person": self.active_engagement_by_person,
        })
    }

    /// True if `person_id` owns this client or has at least one engagement for it.
    pub fn person_can_access_client(&self, client_id: &str, person_id: &str) -> bool {
        let Some(client) = self.clients.iter().find(|c| c.id == client_id) else {
            return false;
        };
        if client.owner_person_id.as_deref() == Some(person_id) {
            return true;
        }
        self.engagements
            .iter()
            .any(|e| e.client_id == client_id && e.person_id == person_id)
    }

    /// Returns `Some(true)` if the engagement exists and belongs to `person_id`,
    /// `Some(false)` if it exists and belongs to someone else, or `None` if not found.
    pub fn person_owns_engagement(&self, engagement_id: &str, person_id: &str) -> Option<bool> {
        self.engagements
            .iter()
            .find(|e| e.id == engagement_id)
            .map(|e| e.person_id == person_id)
    }
}

pub fn clients_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("clients.json")
}

fn load_clients_store_unlocked(root_data_dir: &Path) -> ClientsStore {
    let path = clients_path(root_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return ClientsStore::default();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let _ = crate::backup_corrupt(&path);
        return ClientsStore::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        let _ = crate::backup_corrupt(&path);
        return ClientsStore::default();
    };
    if !v.is_object() {
        let _ = crate::backup_corrupt(&path);
        return ClientsStore::default();
    }
    let clients: Vec<ClientRecord> = v["clients"]
        .as_array()
        .map(|arr| arr.iter().filter_map(ClientRecord::from_json).collect())
        .unwrap_or_default();
    let engagements: Vec<EngagementRecord> = v["engagements"]
        .as_array()
        .map(|arr| arr.iter().filter_map(EngagementRecord::from_json).collect())
        .unwrap_or_default();
    let mut active_engagement_by_person = HashMap::new();
    if let Some(obj) = v["active_engagement_by_person"].as_object() {
        for (pid, eid_val) in obj {
            if let Some(eid) = eid_val.as_str() {
                if crate::valid_person_id(pid) && engagements.iter().any(|e| e.id == eid) {
                    active_engagement_by_person.insert(pid.clone(), eid.to_string());
                }
            }
        }
    }
    ClientsStore {
        clients,
        engagements,
        active_engagement_by_person,
    }
}

fn save_clients_store_unlocked(root_data_dir: &Path, store: &ClientsStore) -> Result<(), String> {
    let path = clients_path(root_data_dir);
    let body = store.to_json().to_string();
    atomic_write_bytes_with_mode(&path, body.as_bytes(), Some(0o600))
        .map_err(|e| format!("save clients.json: {e}"))
}

pub fn load_clients_store(root_data_dir: &Path) -> ClientsStore {
    with_clients_lock(root_data_dir, || load_clients_store_unlocked(root_data_dir))
}

fn mint_unique_id(desired: Option<&str>, fallback_name: &str, existing: &[&str]) -> Result<String, (u16, String)> {
    if let Some(raw) = desired.map(str::trim).filter(|s| !s.is_empty()) {
        let low = raw.to_ascii_lowercase();
        if !valid_entity_id(&low) {
            return Err((
                400,
                "id must be 1..=64 lowercase alphanumeric, '-', or '_' characters".to_string(),
            ));
        }
        if existing.contains(&low.as_str()) {
            return Err((409, format!("id '{low}' already exists")));
        }
        return Ok(low);
    }
    let base = slugify(fallback_name);
    let mut candidate = base.clone();
    let mut n = 2usize;
    while existing.contains(&candidate.as_str()) {
        candidate = format!("{base}-{n}");
        n += 1;
    }
    Ok(candidate)
}

pub fn create_client(root_data_dir: &Path, body: &Value) -> Result<ClientRecord, (u16, String)> {
    create_client_for_person(root_data_dir, None, body)
}

pub fn create_client_for_person(
    root_data_dir: &Path,
    owner_person_id: Option<&str>,
    body: &Value,
) -> Result<ClientRecord, (u16, String)> {
    if !body.is_object() {
        return Err((400, "request body must be a JSON object".to_string()));
    }
    let name = clean_single_line(body["name"].as_str().unwrap_or(""), 120);
    if name.is_empty() {
        return Err((400, "name is required".to_string()));
    }
    let brand_header = clean_single_line(body["brand_header"].as_str().unwrap_or(""), 240);
    let raw_currency = clean_single_line(body["billing_currency"].as_str().unwrap_or("USD"), 12);
    let billing_currency = if raw_currency.is_empty() {
        "USD".to_string()
    } else {
        raw_currency.to_ascii_uppercase()
    };
    let default_rate_usd = non_neg_f64(&body["default_rate_usd"], 0.0, "default_rate_usd")?;
    let contacts = if let Some(v) = body.get("contacts") {
        parse_contacts_field(v)?
    } else {
        Vec::new()
    };
    let notes_md = clean_multiline_md(body["notes_md"].as_str().unwrap_or(""), 16_384);
    let tax_rate_pct = parse_tax_rate_pct(&body["tax_rate_pct"], 0.0)?;
    let payment_terms = match body.get("payment_terms").and_then(|x| x.as_str()) {
        Some(s) => clean_single_line(s, 120),
        None => "Net 30".to_string(),
    };

    with_clients_lock(root_data_dir, || {
        let mut store = load_clients_store_unlocked(root_data_dir);
        let existing: Vec<&str> = store.clients.iter().map(|c| c.id.as_str()).collect();
        let id = mint_unique_id(body["id"].as_str(), &name, &existing)?;
        let ts = now_millis();
        let client = ClientRecord {
            id,
            name,
            brand_header,
            billing_currency,
            default_rate_usd,
            contacts,
            notes_md,
            tax_rate_pct,
            payment_terms,
            owner_person_id: owner_person_id
                .map(str::trim)
                .filter(|s| !s.is_empty() && crate::valid_person_id(s))
                .map(String::from),
            created_ms: ts,
            updated_ms: ts,
        };
        store.clients.push(client.clone());
        save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
        Ok(client)
    })
}

pub fn update_client(
    root_data_dir: &Path,
    client_id: &str,
    body: &Value,
) -> Result<ClientRecord, (u16, String)> {
    let Some(obj) = body.as_object() else {
        return Err((400, "request body must be a JSON object".to_string()));
    };
    let cid = client_id.trim();
    if cid.is_empty() || !valid_entity_id(cid) {
        return Err((404, "client not found".to_string()));
    }
    let next_name = if let Some(v) = obj.get("name") {
        let s = clean_single_line(v.as_str().unwrap_or(""), 120);
        if s.is_empty() {
            return Err((400, "name cannot be empty".to_string()));
        }
        Some(s)
    } else {
        None
    };
    let next_brand = obj
        .get("brand_header")
        .map(|v| clean_single_line(v.as_str().unwrap_or(""), 240));
    let next_currency = obj.get("billing_currency").map(|v| {
        let s = clean_single_line(v.as_str().unwrap_or("USD"), 12);
        if s.is_empty() {
            "USD".to_string()
        } else {
            s.to_ascii_uppercase()
        }
    });
    let next_rate = match obj.get("default_rate_usd") {
        Some(v) => Some(non_neg_f64(v, 0.0, "default_rate_usd")?),
        None => None,
    };
    let next_contacts = match obj.get("contacts") {
        Some(v) => Some(parse_contacts_field(v)?),
        None => None,
    };
    let next_notes = obj
        .get("notes_md")
        .map(|v| clean_multiline_md(v.as_str().unwrap_or(""), 16_384));
    let next_tax = match obj.get("tax_rate_pct") {
        Some(v) => Some(parse_tax_rate_pct(v, 0.0)?),
        None => None,
    };
    let next_terms = obj
        .get("payment_terms")
        .map(|v| clean_single_line(v.as_str().unwrap_or(""), 120));

    with_clients_lock(root_data_dir, || {
        let mut store = load_clients_store_unlocked(root_data_dir);
        let Some(client) = store.clients.iter_mut().find(|c| c.id == cid) else {
            return Err((404, "client not found".to_string()));
        };
        if let Some(n) = next_name {
            client.name = n;
        }
        if let Some(b) = next_brand {
            client.brand_header = b;
        }
        if let Some(c) = next_currency {
            client.billing_currency = c;
        }
        if let Some(r) = next_rate {
            client.default_rate_usd = r;
        }
        if let Some(contacts) = next_contacts {
            client.contacts = contacts;
        }
        if let Some(notes) = next_notes {
            client.notes_md = notes;
        }
        if let Some(tax) = next_tax {
            client.tax_rate_pct = tax;
        }
        if let Some(terms) = next_terms {
            client.payment_terms = terms;
        }
        client.updated_ms = now_millis();
        let updated = client.clone();
        save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
        Ok(updated)
    })
}

pub fn create_engagement(
    root_data_dir: &Path,
    default_person_id: &str,
    body: &Value,
) -> Result<EngagementRecord, (u16, String)> {
    if !body.is_object() {
        return Err((400, "request body must be a JSON object".to_string()));
    }
    let client_id = body["client_id"].as_str().unwrap_or("").trim().to_string();
    if client_id.is_empty() {
        return Err((400, "client_id is required".to_string()));
    }
    let name = clean_single_line(body["name"].as_str().unwrap_or(""), 120);
    if name.is_empty() {
        return Err((400, "name is required".to_string()));
    }
    let person_id = body["person_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_person_id)
        .to_string();
    if !crate::valid_person_id(&person_id) {
        return Err((400, "invalid person_id".to_string()));
    }
    let retainer_hours = non_neg_f64(&body["retainer_hours"], 0.0, "retainer_hours")?;
    let retainer_budget_usd =
        non_neg_f64(&body["retainer_budget_usd"], 0.0, "retainer_budget_usd")?;
    let period = {
        let p = clean_single_line(body["period"].as_str().unwrap_or("monthly"), 32);
        if p.is_empty() {
            "monthly".to_string()
        } else {
            p.to_ascii_lowercase()
        }
    };
    let status = {
        let s = clean_single_line(body["status"].as_str().unwrap_or("active"), 32);
        if s.is_empty() {
            "active".to_string()
        } else {
            s.to_ascii_lowercase()
        }
    };
    let workspace_prefix =
        normalize_workspace_prefix(body["workspace_prefix"].as_str().unwrap_or(""))?;
    let sow_rules = if let Some(v) = body.get("sow_rules") {
        parse_sow_rules_field(v)?
    } else {
        Vec::new()
    };
    let rollover_mode = normalize_rollover_mode_field(&body["rollover_mode"])?;
    let period_start_ms = body["period_start_ms"].as_u64();
    let period_end_ms = body["period_end_ms"].as_u64();
    let activate = body["activate"].as_bool().unwrap_or(false);

    with_clients_lock(root_data_dir, || {
        let mut store = load_clients_store_unlocked(root_data_dir);
        let Some(client) = store.clients.iter().find(|c| c.id == client_id).cloned() else {
            return Err((404, "client not found".to_string()));
        };
        let hourly_rate_usd = non_neg_f64(
            &body["hourly_rate_usd"],
            client.default_rate_usd,
            "hourly_rate_usd",
        )?;
        let existing: Vec<&str> = store.engagements.iter().map(|e| e.id.as_str()).collect();
        let id = mint_unique_id(body["id"].as_str(), &name, &existing)?;
        let ts = now_millis();
        let archived_ms = body["archived_ms"]
            .as_u64()
            .or_else(|| if status == "archived" { Some(ts) } else { None });
        let engagement = EngagementRecord {
            id: id.clone(),
            client_id,
            person_id: person_id.clone(),
            name,
            retainer_hours,
            retainer_budget_usd,
            hourly_rate_usd,
            period,
            status,
            workspace_prefix,
            sow_rules,
            rollover_mode,
            period_start_ms,
            period_end_ms,
            archived_ms,
            created_ms: ts,
            updated_ms: ts,
        };
        store.engagements.push(engagement.clone());
        if activate {
            store.active_engagement_by_person.insert(person_id, id);
        }
        save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
        Ok(engagement)
    })
}

pub fn update_engagement(
    root_data_dir: &Path,
    engagement_id: &str,
    body: &Value,
) -> Result<EngagementRecord, (u16, String)> {
    let Some(obj) = body.as_object() else {
        return Err((400, "request body must be a JSON object".to_string()));
    };
    let eid = engagement_id.trim();
    if eid.is_empty() || !valid_entity_id(eid) {
        return Err((404, "engagement not found".to_string()));
    }
    let next_name = if let Some(v) = obj.get("name") {
        let s = clean_single_line(v.as_str().unwrap_or(""), 120);
        if s.is_empty() {
            return Err((400, "name cannot be empty".to_string()));
        }
        Some(s)
    } else {
        None
    };
    let next_person = if let Some(v) = obj.get("person_id") {
        let p = v.as_str().map(str::trim).unwrap_or("");
        if !crate::valid_person_id(p) {
            return Err((400, "invalid person_id".to_string()));
        }
        Some(p.to_string())
    } else {
        None
    };
    let next_hours = match obj.get("retainer_hours") {
        Some(v) => Some(non_neg_f64(v, 0.0, "retainer_hours")?),
        None => None,
    };
    let next_budget = match obj.get("retainer_budget_usd") {
        Some(v) => Some(non_neg_f64(v, 0.0, "retainer_budget_usd")?),
        None => None,
    };
    let next_rate = match obj.get("hourly_rate_usd") {
        Some(v) => Some(non_neg_f64(v, 0.0, "hourly_rate_usd")?),
        None => None,
    };
    let next_period = obj.get("period").map(|v| {
        let s = clean_single_line(v.as_str().unwrap_or("monthly"), 32);
        if s.is_empty() {
            "monthly".to_string()
        } else {
            s.to_ascii_lowercase()
        }
    });
    let next_status = if let Some(v) = obj.get("status") {
        let s = clean_single_line(v.as_str().unwrap_or(""), 32).to_ascii_lowercase();
        if !matches!(s.as_str(), "active" | "paused" | "completed" | "archived") {
            return Err((
                400,
                "status must be active, paused, completed, or archived".to_string(),
            ));
        }
        Some(s)
    } else {
        None
    };
    let next_prefix = match obj.get("workspace_prefix") {
        Some(v) if v.is_null() => Some(String::new()),
        Some(v) => {
            let raw = v
                .as_str()
                .ok_or_else(|| (400, "workspace_prefix must be a string".to_string()))?;
            Some(normalize_workspace_prefix(raw)?)
        }
        None => None,
    };
    let next_sow = match obj.get("sow_rules") {
        Some(v) => Some(parse_sow_rules_field(v)?),
        None => None,
    };
    let next_rollover = match obj.get("rollover_mode") {
        Some(v) => Some(normalize_rollover_mode_field(v)?),
        None => None,
    };
    let next_period_start = obj.get("period_start_ms").map(|v| v.as_u64());
    let next_period_end = obj.get("period_end_ms").map(|v| v.as_u64());
    let next_archived = obj.get("archived_ms").map(|v| v.as_u64());

    with_clients_lock(root_data_dir, || {
        let mut store = load_clients_store_unlocked(root_data_dir);
        let Some(eng) = store.engagements.iter_mut().find(|e| e.id == eid) else {
            return Err((404, "engagement not found".to_string()));
        };
        let ts = now_millis();
        if let Some(n) = next_name {
            eng.name = n;
        }
        if let Some(p) = next_person {
            eng.person_id = p;
        }
        if let Some(h) = next_hours {
            eng.retainer_hours = h;
        }
        if let Some(b) = next_budget {
            eng.retainer_budget_usd = b;
        }
        if let Some(r) = next_rate {
            eng.hourly_rate_usd = r;
        }
        if let Some(p) = next_period {
            eng.period = p;
        }
        if let Some(pfx) = next_prefix {
            eng.workspace_prefix = pfx;
        }
        if let Some(sow) = next_sow {
            eng.sow_rules = sow;
        }
        if let Some(ro) = next_rollover {
            eng.rollover_mode = ro;
        }
        if let Some(ps) = next_period_start {
            eng.period_start_ms = ps;
        }
        if let Some(pe) = next_period_end {
            eng.period_end_ms = pe;
        }
        if let Some(arch) = next_archived {
            eng.archived_ms = arch;
        }
        if let Some(st) = next_status {
            if st == "archived" && next_archived.is_none() && eng.archived_ms.is_none() {
                eng.archived_ms = Some(ts);
            } else if st != "archived" && next_archived.is_none() {
                eng.archived_ms = None;
            }
            eng.status = st;
        }
        eng.updated_ms = ts;
        let updated = eng.clone();
        save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
        Ok(updated)
    })
}

pub fn resolve_engagement_for_path<'a>(
    store: &'a ClientsStore,
    rel_path: &str,
) -> Option<&'a EngagementRecord> {
    store
        .engagements
        .iter()
        .filter(|e| !e.workspace_prefix.is_empty() && path_matches_prefix(rel_path, &e.workspace_prefix))
        .max_by_key(|e| e.workspace_prefix.len())
}

pub fn switch_engagement(
    root_data_dir: &Path,
    person_id: &str,
    body: &Value,
) -> Result<(Option<String>, Option<EngagementRecord>), (u16, String)> {
    if !body.is_object() {
        return Err((400, "request body must be a JSON object".to_string()));
    }
    let clear_requested = body["clear"].as_bool().unwrap_or(false)
        || body.get("engagement_id").is_some_and(Value::is_null)
        || body.get("id").is_some_and(Value::is_null);
    let requested = body["engagement_id"]
        .as_str()
        .or_else(|| body["id"].as_str())
        .map(str::trim)
        .unwrap_or("");
    if !clear_requested && requested.is_empty() {
        return Err((400, "engagement_id is required".to_string()));
    }
    with_clients_lock(root_data_dir, || {
        let mut store = load_clients_store_unlocked(root_data_dir);
        if clear_requested && requested.is_empty() {
            store.active_engagement_by_person.remove(person_id);
            save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
            return Ok((None, None));
        }
        let Some(eng) = store
            .engagements
            .iter()
            .find(|e| e.id == requested)
            .cloned()
        else {
            return Err((404, "engagement not found".to_string()));
        };
        store
            .active_engagement_by_person
            .insert(person_id.to_string(), eng.id.clone());
        save_clients_store_unlocked(root_data_dir, &store).map_err(|e| (500, e))?;
        Ok((Some(eng.id.clone()), Some(eng)))
    })
}

pub fn active_engagement_for(
    root_data_dir: &Path,
    person_id: &str,
) -> Option<(EngagementRecord, Option<ClientRecord>)> {
    let store = load_clients_store(root_data_dir);
    let eid = store.active_engagement_by_person.get(person_id)?;
    let eng = store.engagements.iter().find(|e| &e.id == eid)?.clone();
    let client = store
        .clients
        .iter()
        .find(|c| c.id == eng.client_id)
        .cloned();
    Some((eng, client))
}

pub fn active_brand_header_for(root_data_dir: &Path, person_id: &str) -> Option<String> {
    let (_, client) = active_engagement_for(root_data_dir, person_id)?;
    let hdr = client?.brand_header.trim().to_string();
    if hdr.is_empty() {
        None
    } else {
        Some(hdr)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelPrice {
    pub input_per_1m_usd: f64,
    pub output_per_1m_usd: f64,
    pub cached_input_per_1m_usd: f64,
}

impl ModelPrice {
    pub fn to_json(&self) -> Value {
        json!({
            "input_per_1m_usd": self.input_per_1m_usd,
            "output_per_1m_usd": self.output_per_1m_usd,
            "cached_input_per_1m_usd": self.cached_input_per_1m_usd,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "model pricing entry must be an object".to_string())?;
        let read_rate = |keys: &[&str], default: f64| -> Result<f64, String> {
            for k in keys {
                if let Some(val) = obj.get(*k) {
                    if val.is_null() {
                        continue;
                    }
                    let n = val
                        .as_f64()
                        .filter(|n| n.is_finite() && *n >= 0.0)
                        .ok_or_else(|| format!("pricing field '{k}' must be a finite non-negative number"))?;
                    if n > 1_000_000.0 {
                        return Err(format!("pricing field '{k}' exceeds maximum allowed rate (1000000)"));
                    }
                    return Ok(if n == 0.0 { 0.0 } else { n });
                }
            }
            Ok(default)
        };
        let input = read_rate(&["input_per_1m_usd", "prompt_per_1m_usd"], 0.0)?;
        let output = read_rate(&["output_per_1m_usd", "completion_per_1m_usd"], 0.0)?;
        let cached = read_rate(
            &["cached_input_per_1m_usd", "cached_per_1m_usd"],
            input * 0.25,
        )?;
        Ok(Self {
            input_per_1m_usd: input,
            output_per_1m_usd: output,
            cached_input_per_1m_usd: cached,
        })
    }
}

pub fn builtin_model_pricing() -> BTreeMap<String, ModelPrice> {
    let entries: &[(&str, f64, f64, f64)] = &[
        ("hy4-flash", 0.07, 0.28, 0.07),
        ("gpt-4o", 2.50, 10.00, 1.25),
        ("gpt-4o-mini", 0.15, 0.60, 0.075),
        ("gpt-4.1", 2.00, 8.00, 0.50),
        ("gpt-4.1-mini", 0.40, 1.60, 0.10),
        ("gpt-4.1-nano", 0.10, 0.40, 0.025),
        ("o3-mini", 1.10, 4.40, 0.55),
        ("o4-mini", 1.10, 4.40, 0.275),
        ("claude-3-5-sonnet", 3.00, 15.00, 0.30),
        ("claude-3-7-sonnet", 3.00, 15.00, 0.30),
        ("claude-sonnet-4", 3.00, 15.00, 0.30),
        ("claude-opus-4", 15.00, 75.00, 1.50),
        ("claude-haiku-3-5", 0.80, 4.00, 0.08),
        ("gemini-2.5-pro", 1.25, 10.00, 0.3125),
        ("gemini-2.5-flash", 0.15, 0.60, 0.0375),
        ("gemini-3.8-flash-high", 0.30, 1.20, 0.075),
        ("default", 0.50, 1.50, 0.125),
    ];
    let mut map = BTreeMap::new();
    for (id, i, o, c) in entries {
        map.insert(
            (*id).to_string(),
            ModelPrice {
                input_per_1m_usd: *i,
                output_per_1m_usd: *o,
                cached_input_per_1m_usd: *c,
            },
        );
    }
    map
}

pub fn model_pricing_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("model_pricing.json")
}

pub fn load_model_pricing_overrides(root_data_dir: &Path) -> BTreeMap<String, ModelPrice> {
    let path = model_pricing_path(root_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    let obj = v["models"]
        .as_object()
        .or_else(|| v.as_object());
    let Some(map_obj) = obj else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (k, val) in map_obj {
        let model = k.trim();
        if model.is_empty() {
            continue;
        }
        if let Ok(price) = ModelPrice::from_json(val) {
            out.insert(model.to_string(), price);
        }
    }
    out
}

pub fn load_effective_model_pricing(root_data_dir: &Path) -> BTreeMap<String, ModelPrice> {
    let mut map = builtin_model_pricing();
    for (k, v) in load_model_pricing_overrides(root_data_dir) {
        map.insert(k, v);
    }
    map
}

pub fn effective_model_pricing_json(root_data_dir: &Path) -> Value {
    let map = load_effective_model_pricing(root_data_dir);
    let mut obj = serde_json::Map::new();
    for (k, v) in map {
        obj.insert(k, v.to_json());
    }
    Value::Object(obj)
}

pub fn save_model_pricing_overrides(
    root_data_dir: &Path,
    overrides_val: &Value,
) -> Result<BTreeMap<String, ModelPrice>, String> {
    let raw_obj = overrides_val
        .get("models")
        .and_then(|v| v.as_object())
        .or_else(|| overrides_val.as_object())
        .ok_or_else(|| "model_pricing must be a JSON object mapping model_id -> rates".to_string())?;
    let mut overrides = load_model_pricing_overrides(root_data_dir);
    for (k, val) in raw_obj {
        let key = clean_single_line(k, 128);
        if key.is_empty() {
            return Err("model_pricing key cannot be empty".to_string());
        }
        if val.is_null() {
            overrides.remove(&key);
            continue;
        }
        let price = ModelPrice::from_json(val)?;
        overrides.insert(key, price);
    }
    let mut models_json = serde_json::Map::new();
    for (k, v) in &overrides {
        models_json.insert(k.clone(), v.to_json());
    }
    let body = json!({ "models": models_json }).to_string();
    atomic_write_bytes_with_mode(&model_pricing_path(root_data_dir), body.as_bytes(), Some(0o600))
        .map_err(|e| format!("save model_pricing.json: {e}"))?;
    Ok(load_effective_model_pricing(root_data_dir))
}

pub fn resolve_model_price(pricing: &BTreeMap<String, ModelPrice>, model_id: &str) -> ModelPrice {
    let trimmed = model_id.trim();
    if let Some(p) = pricing.get(trimmed) {
        return *p;
    }
    let low = trimmed.to_ascii_lowercase();
    if let Some((_, p)) = pricing
        .iter()
        .find(|(k, _)| k.to_ascii_lowercase() == low)
    {
        return *p;
    }
    if let Some((_, p)) = pricing
        .iter()
        .filter(|(k, _)| *k != "default" && low.starts_with(&k.to_ascii_lowercase()))
        .max_by_key(|(k, _)| k.len())
    {
        return *p;
    }
    pricing.get("default").copied().unwrap_or(ModelPrice {
        input_per_1m_usd: 0.50,
        output_per_1m_usd: 1.50,
        cached_input_per_1m_usd: 0.125,
    })
}

pub fn compute_call_cost_usd(
    price: &ModelPrice,
    prompt_tokens: u64,
    completion_tokens: u64,
    cached_tokens: u64,
) -> f64 {
    let cached = cached_tokens.min(prompt_tokens);
    let uncached = prompt_tokens.saturating_sub(cached);
    let in_rate = clean_non_neg_f64(price.input_per_1m_usd);
    let cached_rate = clean_non_neg_f64(price.cached_input_per_1m_usd);
    let out_rate = clean_non_neg_f64(price.output_per_1m_usd);
    let cost = (uncached as f64 / 1_000_000.0) * in_rate
        + (cached as f64 / 1_000_000.0) * cached_rate
        + (completion_tokens as f64 / 1_000_000.0) * out_rate;
    if !cost.is_finite() || cost <= 0.0 {
        return 0.0;
    }
    round_usd_8(cost)
}

pub fn compute_minutes_saved(
    finished: bool,
    answered: bool,
    ok_steps: usize,
    files_written: usize,
    completion_tokens: u64,
) -> f64 {
    let raw = if !finished {
        if ok_steps == 0 && files_written == 0 {
            0.0
        } else {
            (ok_steps as f64) * 2.0 + (files_written as f64) * 4.0
        }
    } else if answered && ok_steps == 0 && files_written == 0 {
        2.0 + (completion_tokens as f64 / 250.0).min(10.0)
    } else {
        3.0 + (ok_steps as f64) * 4.0
            + (files_written as f64) * 8.0
            + (completion_tokens as f64 / 250.0).min(15.0)
    };
    round_2(raw.max(0.0))
}

pub fn compute_billable_value_usd(minutes_saved: f64, hourly_rate_usd: f64) -> f64 {
    if !minutes_saved.is_finite()
        || minutes_saved <= 0.0
        || !hourly_rate_usd.is_finite()
        || hourly_rate_usd <= 0.0
    {
        return 0.0;
    }
    let val = (minutes_saved / 60.0) * hourly_rate_usd;
    if !val.is_finite() || val <= 0.0 {
        return 0.0;
    }
    round_4(val)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunUsage {
    pub model_id: String,
    pub calls: u64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    pub cached_tokens: u64,
    pub latency_ms: u64,
    pub cost_usd: f64,
    pub estimated_minutes_saved: f64,
    pub billable_value_usd: f64,
}

impl RunUsage {
    #[allow(clippy::too_many_arguments)]
    pub fn add_call(
        &mut self,
        model_id: &str,
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
        cached_tokens: u64,
        latency_ms: u64,
        cost_usd: f64,
    ) {
        if !model_id.trim().is_empty() {
            self.model_id = model_id.trim().to_string();
        }
        self.calls = self.calls.saturating_add(1);
        self.prompt_tokens = self.prompt_tokens.saturating_add(prompt_tokens);
        self.completion_tokens = self.completion_tokens.saturating_add(completion_tokens);
        let eff_total = if total_tokens > 0 {
            total_tokens
        } else {
            prompt_tokens.saturating_add(completion_tokens)
        };
        self.total_tokens = self.total_tokens.saturating_add(eff_total);
        self.cached_tokens = self.cached_tokens.saturating_add(cached_tokens);
        self.latency_ms = self.latency_ms.saturating_add(latency_ms);
        self.cost_usd = saturating_add_non_neg_f64(self.cost_usd, cost_usd, round_usd_8);
    }

    pub fn accumulate(&mut self, other: &RunUsage) {
        if !other.model_id.trim().is_empty() {
            self.model_id = other.model_id.clone();
        }
        self.calls = self.calls.saturating_add(other.calls);
        self.prompt_tokens = self.prompt_tokens.saturating_add(other.prompt_tokens);
        self.completion_tokens = self.completion_tokens.saturating_add(other.completion_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        self.cached_tokens = self.cached_tokens.saturating_add(other.cached_tokens);
        self.latency_ms = self.latency_ms.saturating_add(other.latency_ms);
        self.cost_usd = saturating_add_non_neg_f64(self.cost_usd, other.cost_usd, round_usd_8);
        self.estimated_minutes_saved = saturating_add_non_neg_f64(
            self.estimated_minutes_saved,
            other.estimated_minutes_saved,
            round_2,
        );
        self.billable_value_usd = saturating_add_non_neg_f64(
            self.billable_value_usd,
            other.billable_value_usd,
            round_4,
        );
    }

    pub fn finalize_attribution(
        &mut self,
        finished: bool,
        answered: bool,
        ok_steps: usize,
        files_written: usize,
        hourly_rate_usd: f64,
    ) {
        self.estimated_minutes_saved = compute_minutes_saved(
            finished,
            answered,
            ok_steps,
            files_written,
            self.completion_tokens,
        );
        self.billable_value_usd =
            compute_billable_value_usd(self.estimated_minutes_saved, hourly_rate_usd);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "model_id": self.model_id,
            "calls": self.calls,
            "prompt_tokens": self.prompt_tokens,
            "completion_tokens": self.completion_tokens,
            "total_tokens": self.total_tokens,
            "cached_tokens": self.cached_tokens,
            "latency_ms": self.latency_ms,
            "cost_usd": round_usd_8(self.cost_usd),
            "estimated_minutes_saved": round_2(self.estimated_minutes_saved),
            "billable_value_usd": round_4(self.billable_value_usd),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let prompt_tokens = obj.get("prompt_tokens").and_then(|x| x.as_u64()).unwrap_or(0);
        let completion_tokens = obj
            .get("completion_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or(0);
        let total_tokens = obj
            .get("total_tokens")
            .and_then(|x| x.as_u64())
            .unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));
        Some(Self {
            model_id: obj
                .get("model_id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            calls: obj.get("calls").and_then(|x| x.as_u64()).unwrap_or(0),
            prompt_tokens,
            completion_tokens,
            total_tokens,
            cached_tokens: obj
                .get("cached_tokens")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            latency_ms: obj.get("latency_ms").and_then(|x| x.as_u64()).unwrap_or(0),
            cost_usd: obj
                .get("cost_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            estimated_minutes_saved: obj
                .get("estimated_minutes_saved")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            billable_value_usd: obj
                .get("billable_value_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
        })
    }
}

#[derive(Clone, Debug)]
pub struct UsageLedgerEntry {
    pub ts_ms: u64,
    pub run_id: String,
    pub thread_id: String,
    pub person_id: String,
    pub engagement_id: Option<String>,
    pub client_id: Option<String>,
    pub source: String,
    pub finished: bool,
    pub answered: bool,
    pub usage: RunUsage,
}

impl UsageLedgerEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "ts_ms": self.ts_ms,
            "run_id": self.run_id,
            "thread_id": self.thread_id,
            "person_id": self.person_id,
            "engagement_id": self.engagement_id,
            "client_id": self.client_id,
            "source": self.source,
            "finished": self.finished,
            "answered": self.answered,
            "usage": self.usage.to_json(),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let usage = obj
            .get("usage")
            .and_then(RunUsage::from_json)
            .or_else(|| RunUsage::from_json(v))?;
        Some(Self {
            ts_ms: obj
                .get("ts_ms")
                .or_else(|| obj.get("ts"))
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            run_id: obj
                .get("run_id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            thread_id: obj
                .get("thread_id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            person_id: obj
                .get("person_id")
                .and_then(|x| x.as_str())
                .unwrap_or("default")
                .to_string(),
            engagement_id: obj
                .get("engagement_id")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            client_id: obj
                .get("client_id")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            source: obj
                .get("source")
                .and_then(|x| x.as_str())
                .unwrap_or("agent")
                .to_string(),
            finished: obj
                .get("finished")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            answered: obj
                .get("answered")
                .and_then(|x| x.as_bool())
                .unwrap_or(false),
            usage,
        })
    }
}

pub fn usage_ledger_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("usage_ledger.jsonl")
}

pub fn append_usage_ledger(person_data_dir: &Path, entry: &UsageLedgerEntry) {
    with_records_lock(person_data_dir, || {
        let path = usage_ledger_path(person_data_dir);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let line = format!("{}\n", entry.to_json());
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
            }
            let _ = f.write_all(line.as_bytes());
        }
    });
}

fn load_usage_ledger_unlocked(person_data_dir: &Path) -> Vec<UsageLedgerEntry> {
    let path = usage_ledger_path(person_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let _ = crate::backup_corrupt(&path);
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut had_corrupt = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed)
            .ok()
            .and_then(|v| UsageLedgerEntry::from_json(&v))
        {
            Some(entry) => entries.push(entry),
            None => had_corrupt = true,
        }
    }
    if had_corrupt {
        if entries.is_empty() {
            let _ = crate::backup_corrupt(&path);
        } else {
            let _ = crate::backup_corrupt_copy(&path);
            let mut clean_buf = String::new();
            for e in &entries {
                clean_buf.push_str(&e.to_json().to_string());
                clean_buf.push('\n');
            }
            let _ = atomic_write_bytes_with_mode(&path, clean_buf.as_bytes(), Some(0o600));
        }
    }
    entries
}

pub fn load_usage_ledger(person_data_dir: &Path) -> Vec<UsageLedgerEntry> {
    with_records_lock(person_data_dir, || load_usage_ledger_unlocked(person_data_dir))
}

pub fn engagement_spent_usd(
    root_data_dir: &Path,
    person_data_dir: &Path,
    engagement_id: &str,
) -> f64 {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.iter().any(|existing| existing == &p) {
            dirs.push(p);
        }
    };
    push_unique(person_data_dir.to_path_buf());
    push_unique(root_data_dir.to_path_buf());
    let people_dir = root_data_dir.join("people");
    if let Ok(rd) = std::fs::read_dir(&people_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                push_unique(p);
            }
        }
    }
    let mut total = 0.0_f64;
    for dir in dirs {
        for e in load_usage_ledger(&dir) {
            if e.engagement_id.as_deref() == Some(engagement_id) {
                total = saturating_add_non_neg_f64(total, e.usage.cost_usd, round_usd_8);
            }
        }
    }
    round_usd_8(total)
}

pub fn find_pending_budget_gate(
    person_data_dir: &Path,
    engagement_id: &str,
    thread_id: &str,
) -> Option<String> {
    load_decisions(person_data_dir).into_iter().find_map(|d| {
        if d["status"].as_str() == Some("pending")
            && d["kind"].as_str() == Some("budget_gate")
            && d["engagement_id"].as_str() == Some(engagement_id)
            && d["thread_id"].as_str() == Some(thread_id)
        {
            d["id"].as_str().map(str::to_string)
        } else {
            None
        }
    })
}

pub fn consume_approved_budget_gate(
    person_data_dir: &Path,
    engagement_id: &str,
) -> Option<String> {
    with_records_lock(person_data_dir, || {
        let path = decisions_path(person_data_dir);
        let mut items = load_decisions(person_data_dir);
        let idx = items.iter().position(|d| {
            d["status"].as_str() == Some("approved")
                && d["kind"].as_str() == Some("budget_gate")
                && d["engagement_id"].as_str() == Some(engagement_id)
                && d["budget_gate_consumed"].as_bool() != Some(true)
        })?;
        items[idx]["budget_gate_consumed"] = json!(true);
        items[idx]["budget_gate_consumed_ts"] = json!(now_millis());
        let id = items[idx]["id"].as_str().map(str::to_string)?;
        save_array(&path, "decisions", &items);
        Some(id)
    })
}

pub fn compute_metering_summary(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person_id: &str,
    engagement_filter: Option<&str>,
    client_filter: Option<&str>,
    window_days: u64,
) -> Value {
    let store = load_clients_store(root_data_dir);
    let eng_map: HashMap<&str, &EngagementRecord> = store
        .engagements
        .iter()
        .map(|e| (e.id.as_str(), e))
        .collect();
    let client_map: HashMap<&str, &ClientRecord> =
        store.clients.iter().map(|c| (c.id.as_str(), c)).collect();

    let mut entries = load_usage_ledger(person_data_dir);
    if entries.is_empty() && !usage_ledger_path(person_data_dir).exists() {
        for w in load_work(person_data_dir) {
            if let Some(usage) = w.get("usage").and_then(RunUsage::from_json) {
                let eid = w["engagement_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let cid = eid
                    .as_deref()
                    .and_then(|id| eng_map.get(id).map(|e| e.client_id.clone()));
                entries.push(UsageLedgerEntry {
                    ts_ms: w["ts"].as_u64().unwrap_or(0),
                    run_id: String::new(),
                    thread_id: w["thread_id"].as_str().unwrap_or("").to_string(),
                    person_id: person_id.to_string(),
                    engagement_id: eid,
                    client_id: cid,
                    source: "work".to_string(),
                    finished: w["finished"].as_bool().unwrap_or(true),
                    answered: w["answered"].as_bool().unwrap_or(false),
                    usage,
                });
            }
        }
    }

    let now_ms = now_millis();
    let clamped_days = window_days.clamp(1, 3650);
    let cutoff_ms = now_ms.saturating_sub(clamped_days.saturating_mul(86_400_000));
    let eng_f = engagement_filter.map(str::trim).filter(|s| !s.is_empty());
    let cli_f = client_filter.map(str::trim).filter(|s| !s.is_empty());

    let mut runs: u64 = 0;
    let mut prompt_tokens: u64 = 0;
    let mut completion_tokens: u64 = 0;
    let mut total_tokens: u64 = 0;
    let mut cached_tokens: u64 = 0;
    let mut cost_usd: f64 = 0.0;
    let mut minutes_saved: f64 = 0.0;
    let mut billable_value_usd: f64 = 0.0;

    #[derive(Default)]
    struct EngAgg {
        runs: u64,
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
        cost_usd: f64,
        minutes_saved: f64,
        billable_value_usd: f64,
    }
    #[derive(Default)]
    struct ModelAgg {
        runs: u64,
        calls: u64,
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
        cached_tokens: u64,
        cost_usd: f64,
    }
    #[derive(Default)]
    struct DayAgg {
        runs: u64,
        prompt_tokens: u64,
        completion_tokens: u64,
        total_tokens: u64,
        cost_usd: f64,
        minutes_saved: f64,
        billable_value_usd: f64,
    }

    let mut by_eng: BTreeMap<String, EngAgg> = BTreeMap::new();
    let mut by_mod: BTreeMap<String, ModelAgg> = BTreeMap::new();
    let mut by_day: BTreeMap<String, DayAgg> = BTreeMap::new();

    for e in entries {
        if e.ts_ms < cutoff_ms {
            continue;
        }
        let eid = e.engagement_id.as_deref().unwrap_or("");
        let resolved_cid = e
            .client_id
            .as_deref()
            .or_else(|| eng_map.get(eid).map(|eng| eng.client_id.as_str()))
            .unwrap_or("");
        if let Some(f) = eng_f {
            if eid != f {
                continue;
            }
        }
        if let Some(f) = cli_f {
            if resolved_cid != f {
                continue;
            }
        }

        runs = runs.saturating_add(1);
        prompt_tokens = prompt_tokens.saturating_add(e.usage.prompt_tokens);
        completion_tokens = completion_tokens.saturating_add(e.usage.completion_tokens);
        total_tokens = total_tokens.saturating_add(e.usage.total_tokens);
        cached_tokens = cached_tokens.saturating_add(e.usage.cached_tokens);
        cost_usd = saturating_add_non_neg_f64(cost_usd, e.usage.cost_usd, round_usd_8);
        minutes_saved = saturating_add_non_neg_f64(
            minutes_saved,
            e.usage.estimated_minutes_saved,
            round_2,
        );
        billable_value_usd = saturating_add_non_neg_f64(
            billable_value_usd,
            e.usage.billable_value_usd,
            round_4,
        );

        let ea = by_eng.entry(eid.to_string()).or_default();
        ea.runs = ea.runs.saturating_add(1);
        ea.prompt_tokens = ea.prompt_tokens.saturating_add(e.usage.prompt_tokens);
        ea.completion_tokens = ea.completion_tokens.saturating_add(e.usage.completion_tokens);
        ea.total_tokens = ea.total_tokens.saturating_add(e.usage.total_tokens);
        ea.cost_usd = saturating_add_non_neg_f64(ea.cost_usd, e.usage.cost_usd, round_usd_8);
        ea.minutes_saved = saturating_add_non_neg_f64(
            ea.minutes_saved,
            e.usage.estimated_minutes_saved,
            round_2,
        );
        ea.billable_value_usd = saturating_add_non_neg_f64(
            ea.billable_value_usd,
            e.usage.billable_value_usd,
            round_4,
        );

        let model_key = if e.usage.model_id.trim().is_empty() {
            "none".to_string()
        } else {
            e.usage.model_id.clone()
        };
        let ma = by_mod.entry(model_key).or_default();
        ma.runs = ma.runs.saturating_add(1);
        ma.calls = ma.calls.saturating_add(e.usage.calls);
        ma.prompt_tokens = ma.prompt_tokens.saturating_add(e.usage.prompt_tokens);
        ma.completion_tokens = ma.completion_tokens.saturating_add(e.usage.completion_tokens);
        ma.total_tokens = ma.total_tokens.saturating_add(e.usage.total_tokens);
        ma.cached_tokens = ma.cached_tokens.saturating_add(e.usage.cached_tokens);
        ma.cost_usd = saturating_add_non_neg_f64(ma.cost_usd, e.usage.cost_usd, round_usd_8);

        let day_key = date_string_local(e.ts_ms);
        let da = by_day.entry(day_key).or_default();
        da.runs = da.runs.saturating_add(1);
        da.prompt_tokens = da.prompt_tokens.saturating_add(e.usage.prompt_tokens);
        da.completion_tokens = da.completion_tokens.saturating_add(e.usage.completion_tokens);
        da.total_tokens = da.total_tokens.saturating_add(e.usage.total_tokens);
        da.cost_usd = saturating_add_non_neg_f64(da.cost_usd, e.usage.cost_usd, round_usd_8);
        da.minutes_saved = saturating_add_non_neg_f64(
            da.minutes_saved,
            e.usage.estimated_minutes_saved,
            round_2,
        );
        da.billable_value_usd = saturating_add_non_neg_f64(
            da.billable_value_usd,
            e.usage.billable_value_usd,
            round_4,
        );
    }

    let retainer_burn_pct = if let Some(eid) = eng_f {
        eng_map
            .get(eid)
            .filter(|e| e.retainer_budget_usd > 0.0)
            .map(|e| round_2((cost_usd / e.retainer_budget_usd) * 100.0))
            .unwrap_or(0.0)
    } else if let Some(cid) = cli_f {
        let budget: f64 = store
            .engagements
            .iter()
            .filter(|e| e.client_id == cid && e.retainer_budget_usd > 0.0)
            .map(|e| e.retainer_budget_usd)
            .sum();
        if budget > 0.0 {
            round_2((cost_usd / budget) * 100.0)
        } else {
            0.0
        }
    } else if let Some(active_eid) = store.active_engagement_by_person.get(person_id) {
        if let Some(eng) = eng_map.get(active_eid.as_str()) {
            if eng.retainer_budget_usd > 0.0 {
                let spent = by_eng
                    .get(active_eid.as_str())
                    .map(|a| a.cost_usd)
                    .unwrap_or(0.0);
                round_2((spent / eng.retainer_budget_usd) * 100.0)
            } else {
                0.0
            }
        } else {
            0.0
        }
    } else {
        0.0
    };

    let mut by_engagement: Vec<Value> = by_eng
        .into_iter()
        .map(|(eid, agg)| {
            let eng = eng_map.get(eid.as_str()).copied();
            let cid = eng.map(|e| e.client_id.as_str()).unwrap_or("");
            let cname = client_map.get(cid).map(|c| c.name.as_str()).unwrap_or("");
            let budget = eng.map(|e| e.retainer_budget_usd).unwrap_or(0.0);
            let burn = if budget > 0.0 {
                round_2((agg.cost_usd / budget) * 100.0)
            } else {
                0.0
            };
            json!({
                "engagement_id": eid,
                "engagement_name": eng.map(|e| e.name.as_str()).unwrap_or("Unassigned"),
                "client_id": cid,
                "client_name": cname,
                "runs": agg.runs,
                "prompt_tokens": agg.prompt_tokens,
                "completion_tokens": agg.completion_tokens,
                "total_tokens": agg.total_tokens,
                "cost_usd": round_usd_8(agg.cost_usd),
                "minutes_saved": round_2(agg.minutes_saved),
                "billable_value_usd": round_4(agg.billable_value_usd),
                "retainer_budget_usd": round_4(budget),
                "retainer_hours": round_4(eng.map(|e| e.retainer_hours).unwrap_or(0.0)),
                "retainer_burn_pct": burn,
            })
        })
        .collect();
    by_engagement.sort_by(|a, b| {
        b["cost_usd"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["cost_usd"].as_f64().unwrap_or(0.0))
            .then_with(|| {
                a["engagement_id"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["engagement_id"].as_str().unwrap_or(""))
            })
    });

    let mut by_model: Vec<Value> = by_mod
        .into_iter()
        .map(|(mid, agg)| {
            json!({
                "model_id": mid,
                "runs": agg.runs,
                "calls": agg.calls,
                "prompt_tokens": agg.prompt_tokens,
                "completion_tokens": agg.completion_tokens,
                "total_tokens": agg.total_tokens,
                "cached_tokens": agg.cached_tokens,
                "cost_usd": round_usd_8(agg.cost_usd),
            })
        })
        .collect();
    by_model.sort_by(|a, b| {
        b["cost_usd"]
            .as_f64()
            .unwrap_or(0.0)
            .total_cmp(&a["cost_usd"].as_f64().unwrap_or(0.0))
            .then_with(|| {
                a["model_id"]
                    .as_str()
                    .unwrap_or("")
                    .cmp(b["model_id"].as_str().unwrap_or(""))
            })
    });

    let daily_series: Vec<Value> = by_day
        .into_iter()
        .map(|(date, agg)| {
            json!({
                "date": date,
                "runs": agg.runs,
                "prompt_tokens": agg.prompt_tokens,
                "completion_tokens": agg.completion_tokens,
                "total_tokens": agg.total_tokens,
                "cost_usd": round_usd_8(agg.cost_usd),
                "minutes_saved": round_2(agg.minutes_saved),
                "billable_value_usd": round_4(agg.billable_value_usd),
            })
        })
        .collect();

    json!({
        "window_days": clamped_days,
        "engagement_id": eng_f,
        "client_id": cli_f,
        "totals": {
            "runs": runs,
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "total_tokens": total_tokens,
            "cached_tokens": cached_tokens,
            "cost_usd": round_usd_8(cost_usd),
            "minutes_saved": round_2(minutes_saved),
            "billable_value_usd": round_4(billable_value_usd),
            "retainer_burn_pct": retainer_burn_pct,
        },
        "by_engagement": by_engagement,
        "by_model": by_model,
        "daily_series": daily_series,
    })
}

// ---------------------------------------------------------------------------
// Time & Expense Entries, Client Invoicing & Engagement Context (v0.37)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct TimeExpenseEntry {
    pub id: String,
    pub person_id: String,
    pub client_id: String,
    pub engagement_id: String,
    pub kind: String,
    pub description: String,
    pub hours: f64,
    pub rate_usd: f64,
    pub amount_usd: f64,
    pub billable: bool,
    pub invoiced_invoice_id: Option<String>,
    pub date: String,
    pub ts_ms: u64,
}

impl TimeExpenseEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "person_id": self.person_id,
            "client_id": self.client_id,
            "engagement_id": self.engagement_id,
            "kind": self.kind,
            "description": self.description,
            "hours": round_4(self.hours),
            "rate_usd": round_4(self.rate_usd),
            "amount_usd": round_4(self.amount_usd),
            "billable": self.billable,
            "invoiced_invoice_id": self.invoiced_invoice_id,
            "date": self.date,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj.get("id")?.as_str()?.trim().to_string();
        if id.is_empty() || !valid_entity_id(&id) {
            return None;
        }
        let engagement_id = obj.get("engagement_id")?.as_str()?.trim().to_string();
        let client_id = obj
            .get("client_id")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if engagement_id.is_empty() {
            return None;
        }
        let kind = match obj
            .get("kind")
            .and_then(|x| x.as_str())
            .unwrap_or("time")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "expense" => "expense".to_string(),
            "adjustment" => "adjustment".to_string(),
            _ => "time".to_string(),
        };
        let description = clean_single_line(
            obj.get("description").and_then(|x| x.as_str()).unwrap_or(""),
            300,
        );
        if description.is_empty() {
            return None;
        }
        let hours = obj
            .get("hours")
            .and_then(|x| x.as_f64())
            .filter(|n| n.is_finite() && *n >= 0.0)
            .unwrap_or(0.0);
        let rate_usd = obj
            .get("rate_usd")
            .and_then(|x| x.as_f64())
            .filter(|n| n.is_finite() && *n >= 0.0)
            .unwrap_or(0.0);
        let amount_usd = obj
            .get("amount_usd")
            .and_then(|x| x.as_f64())
            .filter(|n| n.is_finite())
            .unwrap_or_else(|| round_4(hours * rate_usd));
        let ts_ms = obj.get("ts_ms").and_then(|x| x.as_u64()).unwrap_or(0);
        let date = obj
            .get("date")
            .and_then(|x| x.as_str())
            .map(|s| clean_single_line(s, 32))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| date_string_local(ts_ms));
        Some(Self {
            id,
            person_id: obj
                .get("person_id")
                .and_then(|x| x.as_str())
                .unwrap_or("default")
                .to_string(),
            client_id,
            engagement_id,
            kind,
            description,
            hours,
            rate_usd,
            amount_usd,
            billable: obj.get("billable").and_then(|x| x.as_bool()).unwrap_or(true),
            invoiced_invoice_id: obj
                .get("invoiced_invoice_id")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            date,
            ts_ms,
        })
    }
}

pub fn time_entries_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("time_entries.jsonl")
}

fn load_time_entries_unlocked(person_data_dir: &Path) -> Vec<TimeExpenseEntry> {
    let path = time_entries_path(person_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let _ = crate::backup_corrupt(&path);
        return Vec::new();
    };
    let mut entries = Vec::new();
    let mut had_corrupt = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed)
            .ok()
            .and_then(|v| TimeExpenseEntry::from_json(&v))
        {
            Some(entry) => entries.push(entry),
            None => had_corrupt = true,
        }
    }
    if had_corrupt {
        if entries.is_empty() {
            let _ = crate::backup_corrupt(&path);
        } else {
            let _ = crate::backup_corrupt_copy(&path);
            let _ = save_time_entries_unlocked(person_data_dir, &entries);
        }
    }
    entries
}

fn save_time_entries_unlocked(
    person_data_dir: &Path,
    entries: &[TimeExpenseEntry],
) -> Result<(), String> {
    let path = time_entries_path(person_data_dir);
    let mut buf = String::new();
    for e in entries {
        buf.push_str(&e.to_json().to_string());
        buf.push('\n');
    }
    atomic_write_bytes_with_mode(&path, buf.as_bytes(), Some(0o600))
        .map_err(|e| format!("save time_entries.jsonl: {e}"))
}

pub fn load_time_entries(person_data_dir: &Path) -> Vec<TimeExpenseEntry> {
    with_records_lock(Path::new(""), || load_time_entries_unlocked(person_data_dir))
}

pub fn create_time_entry(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person_id: &str,
    body: &Value,
) -> Result<TimeExpenseEntry, (u16, String)> {
    if !body.is_object() {
        return Err((400, "request body must be a JSON object".to_string()));
    }
    let engagement_id = body["engagement_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "engagement_id is required".to_string()))?
        .to_string();

    let store = load_clients_store(root_data_dir);
    let Some(eng) = store.engagements.iter().find(|e| e.id == engagement_id) else {
        return Err((404, "engagement not found".to_string()));
    };
    let client = store.clients.iter().find(|c| c.id == eng.client_id);

    let req_client_id = body["client_id"].as_str().map(str::trim).unwrap_or("");
    if !req_client_id.is_empty() && req_client_id != eng.client_id {
        return Err((
            400,
            format!(
                "client_id '{req_client_id}' does not match engagement's client '{}'",
                eng.client_id
            ),
        ));
    }

    let kind_raw = clean_single_line(body["kind"].as_str().unwrap_or("time"), 24).to_ascii_lowercase();
    let kind = match kind_raw.as_str() {
        "time" | "expense" | "adjustment" => kind_raw,
        _ => return Err((400, "kind must be time, expense, or adjustment".to_string())),
    };
    let description = clean_single_line(body["description"].as_str().unwrap_or(""), 300);
    if description.is_empty() {
        return Err((400, "description is required".to_string()));
    }

    let default_rate = if eng.hourly_rate_usd > 0.0 {
        eng.hourly_rate_usd
    } else {
        client.map(|c| c.default_rate_usd).unwrap_or(0.0)
    };

    let (hours, rate_usd, amount_usd) = if kind == "time" {
        let hours = non_neg_f64(&body["hours"], 0.0, "hours")?;
        if hours <= 0.0 {
            return Err((400, "hours must be greater than 0 for time entries".to_string()));
        }
        let rate = match body.get("rate_usd") {
            Some(v) if !v.is_null() => {
                let r = non_neg_f64(v, default_rate, "rate_usd")?;
                if r == 0.0 && default_rate > 0.0 && body["rate_usd"].as_f64().is_none() {
                    default_rate
                } else {
                    r
                }
            }
            _ => default_rate,
        };
        let amount = match body.get("amount_usd") {
            Some(v) if !v.is_null() => non_neg_f64(v, round_4(hours * rate), "amount_usd")?,
            _ => round_4(hours * rate),
        };
        (round_4(hours), round_4(rate), round_4(amount))
    } else if kind == "expense" {
        let amount = non_neg_f64(&body["amount_usd"], 0.0, "amount_usd")?;
        if amount <= 0.0 {
            return Err((400, "amount_usd must be greater than 0 for expense entries".to_string()));
        }
        (0.0, 0.0, round_4(amount))
    } else {
        let Some(amt) = body["amount_usd"].as_f64().filter(|n| n.is_finite()) else {
            return Err((400, "amount_usd must be a finite number for adjustment entries".to_string()));
        };
        if amt.abs() > MAX_FINITE_BUDGET_OR_RATE {
            return Err((400, "amount_usd exceeds maximum supported value".to_string()));
        }
        (0.0, 0.0, round_4(amt))
    };

    let billable = body["billable"].as_bool().unwrap_or(true);
    let ts_ms = body["ts_ms"].as_u64().unwrap_or_else(now_millis);
    let date = body["date"]
        .as_str()
        .map(|s| clean_single_line(s, 32))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| date_string_local(ts_ms));

    with_records_lock(Path::new(""), || {
        let mut entries = load_time_entries_unlocked(person_data_dir);
        let id = format!("te-{ts_ms}-{}", next_seq());
        let entry = TimeExpenseEntry {
            id,
            person_id: person_id.to_string(),
            client_id: eng.client_id.clone(),
            engagement_id,
            kind,
            description,
            hours,
            rate_usd,
            amount_usd,
            billable,
            invoiced_invoice_id: None,
            date,
            ts_ms,
        };
        entries.push(entry.clone());
        save_time_entries_unlocked(person_data_dir, &entries).map_err(|e| (500, e))?;
        Ok(entry)
    })
}

pub fn delete_time_entry(
    person_data_dir: &Path,
    entry_id: &str,
) -> Result<TimeExpenseEntry, (u16, String)> {
    let target = entry_id.trim();
    if target.is_empty() {
        return Err((400, "time entry id is required".to_string()));
    }
    with_records_lock(Path::new(""), || {
        let mut entries = load_time_entries_unlocked(person_data_dir);
        let Some(pos) = entries.iter().position(|e| e.id == target) else {
            return Err((404, "time entry not found".to_string()));
        };
        let removed = entries.remove(pos);
        save_time_entries_unlocked(person_data_dir, &entries).map_err(|e| (500, e))?;
        Ok(removed)
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct InvoiceLineItem {
    pub kind: String,
    pub description: String,
    pub quantity: f64,
    pub unit_label: String,
    pub unit_price_usd: f64,
    pub amount_usd: f64,
    pub source_id: Option<String>,
}

impl InvoiceLineItem {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "description": self.description,
            "quantity": round_4(self.quantity),
            "unit_label": self.unit_label,
            "unit_price_usd": round_4(self.unit_price_usd),
            "amount_usd": round_4(self.amount_usd),
            "source_id": self.source_id,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let description = clean_single_line(obj.get("description")?.as_str()?, 300);
        if description.is_empty() {
            return None;
        }
        Some(Self {
            kind: clean_single_line(
                obj.get("kind").and_then(|x| x.as_str()).unwrap_or("time"),
                32,
            ),
            description,
            quantity: obj
                .get("quantity")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(1.0),
            unit_label: clean_single_line(
                obj.get("unit_label").and_then(|x| x.as_str()).unwrap_or("ea"),
                24,
            ),
            unit_price_usd: obj
                .get("unit_price_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            amount_usd: obj
                .get("amount_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            source_id: obj
                .get("source_id")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct InvoiceRecord {
    pub id: String,
    pub invoice_number: String,
    pub person_id: String,
    pub client_id: String,
    pub client_name: String,
    pub engagement_id: String,
    pub engagement_name: String,
    pub period_label: String,
    pub currency: String,
    pub payment_terms: String,
    pub status: String,
    pub line_items: Vec<InvoiceLineItem>,
    pub subtotal_usd: f64,
    pub tax_rate_pct: f64,
    pub tax_amount_usd: f64,
    pub total_usd: f64,
    pub include_llm_cost: bool,
    pub include_time_entries: bool,
    pub deliverable_paths: Vec<String>,
    pub notes: String,
    pub created_ms: u64,
    pub updated_ms: u64,
    pub issued_ms: Option<u64>,
    pub paid_ms: Option<u64>,
    pub voided_ms: Option<u64>,
}

impl InvoiceRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "invoice_number": self.invoice_number,
            "person_id": self.person_id,
            "client_id": self.client_id,
            "client_name": self.client_name,
            "engagement_id": self.engagement_id,
            "engagement_name": self.engagement_name,
            "period_label": self.period_label,
            "currency": self.currency,
            "payment_terms": self.payment_terms,
            "status": self.status,
            "line_items": self.line_items.iter().map(InvoiceLineItem::to_json).collect::<Vec<_>>(),
            "subtotal_usd": round_2(self.subtotal_usd),
            "tax_rate_pct": round_4(self.tax_rate_pct),
            "tax_amount_usd": round_2(self.tax_amount_usd),
            "total_usd": round_2(self.total_usd),
            "include_llm_cost": self.include_llm_cost,
            "include_time_entries": self.include_time_entries,
            "deliverable_paths": self.deliverable_paths,
            "notes": self.notes,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
            "issued_ms": self.issued_ms,
            "paid_ms": self.paid_ms,
            "voided_ms": self.voided_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let id = obj.get("id")?.as_str()?.trim().to_string();
        if !valid_entity_id(&id) {
            return None;
        }
        let engagement_id = obj.get("engagement_id")?.as_str()?.trim().to_string();
        let client_id = obj.get("client_id")?.as_str()?.trim().to_string();
        if engagement_id.is_empty() || client_id.is_empty() {
            return None;
        }
        let line_items = obj
            .get("line_items")
            .and_then(|x| x.as_array())
            .map(|arr| arr.iter().filter_map(InvoiceLineItem::from_json).collect())
            .unwrap_or_default();
        let deliverable_paths = obj
            .get("deliverable_paths")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let status = match obj
            .get("status")
            .and_then(|x| x.as_str())
            .unwrap_or("draft")
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "issued" => "issued".to_string(),
            "paid" => "paid".to_string(),
            "void" => "void".to_string(),
            _ => "draft".to_string(),
        };
        Some(Self {
            id,
            invoice_number: clean_single_line(
                obj.get("invoice_number")
                    .and_then(|x| x.as_str())
                    .unwrap_or(""),
                48,
            ),
            person_id: obj
                .get("person_id")
                .and_then(|x| x.as_str())
                .unwrap_or("default")
                .to_string(),
            client_id,
            client_name: clean_single_line(
                obj.get("client_name")
                    .and_then(|x| x.as_str())
                    .unwrap_or(""),
                120,
            ),
            engagement_id,
            engagement_name: clean_single_line(
                obj.get("engagement_name")
                    .and_then(|x| x.as_str())
                    .unwrap_or(""),
                120,
            ),
            period_label: clean_single_line(
                obj.get("period_label")
                    .and_then(|x| x.as_str())
                    .unwrap_or(""),
                64,
            ),
            currency: clean_single_line(
                obj.get("currency").and_then(|x| x.as_str()).unwrap_or("USD"),
                12,
            )
            .to_ascii_uppercase(),
            payment_terms: clean_single_line(
                obj.get("payment_terms")
                    .and_then(|x| x.as_str())
                    .unwrap_or("Net 30"),
                120,
            ),
            status,
            line_items,
            subtotal_usd: obj
                .get("subtotal_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            tax_rate_pct: obj
                .get("tax_rate_pct")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite() && *n >= 0.0)
                .unwrap_or(0.0),
            tax_amount_usd: obj
                .get("tax_amount_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            total_usd: obj
                .get("total_usd")
                .and_then(|x| x.as_f64())
                .filter(|n| n.is_finite())
                .unwrap_or(0.0),
            include_llm_cost: obj
                .get("include_llm_cost")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            include_time_entries: obj
                .get("include_time_entries")
                .and_then(|x| x.as_bool())
                .unwrap_or(true),
            deliverable_paths,
            notes: clean_multiline_md(
                obj.get("notes").and_then(|x| x.as_str()).unwrap_or(""),
                4096,
            ),
            created_ms: obj.get("created_ms").and_then(|x| x.as_u64()).unwrap_or(0),
            updated_ms: obj.get("updated_ms").and_then(|x| x.as_u64()).unwrap_or(0),
            issued_ms: obj.get("issued_ms").and_then(|x| x.as_u64()),
            paid_ms: obj.get("paid_ms").and_then(|x| x.as_u64()),
            voided_ms: obj.get("voided_ms").and_then(|x| x.as_u64()),
        })
    }
}

pub fn invoices_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("invoices.json")
}

fn load_invoices_unlocked(person_data_dir: &Path) -> Vec<InvoiceRecord> {
    let path = invoices_path(person_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        let _ = crate::backup_corrupt(&path);
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        let _ = crate::backup_corrupt(&path);
        return Vec::new();
    };
    let Some(arr) = v.as_object().and_then(|m| m.get("invoices")).and_then(|x| x.as_array()) else {
        let _ = crate::backup_corrupt(&path);
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    let mut had_corrupt = false;
    for item in arr {
        match InvoiceRecord::from_json(item) {
            Some(rec) => out.push(rec),
            None => had_corrupt = true,
        }
    }
    if had_corrupt {
        if out.is_empty() {
            let _ = crate::backup_corrupt(&path);
        } else {
            let _ = crate::backup_corrupt_copy(&path);
            let _ = save_invoices_unlocked(person_data_dir, &out);
        }
    }
    out
}

fn save_invoices_unlocked(person_data_dir: &Path, invoices: &[InvoiceRecord]) -> Result<(), String> {
    let path = invoices_path(person_data_dir);
    let body = json!({
        "invoices": invoices.iter().map(InvoiceRecord::to_json).collect::<Vec<_>>(),
    })
    .to_string();
    atomic_write_bytes_with_mode(&path, body.as_bytes(), Some(0o600))
        .map_err(|e| format!("save invoices.json: {e}"))
}

pub fn load_invoices(person_data_dir: &Path) -> Vec<InvoiceRecord> {
    with_records_lock(Path::new(""), || load_invoices_unlocked(person_data_dir))
}

fn md_safe_inline(raw: &str) -> String {
    raw.replace(['\r', '\n', '\0'], " ")
        .replace('|', "/")
        .trim()
        .to_string()
}

fn render_invoice_markdown(inv: &InvoiceRecord, client: &ClientRecord) -> String {
    let mut md = format!(
        "# Invoice {}\n\n\
         Client: {}\n\
         Engagement: {}\n\
         Period: {}\n\
         Status: {}\n\
         Payment Terms: {}\n\
         Currency: {}\n",
        md_safe_inline(&inv.invoice_number),
        md_safe_inline(&inv.client_name),
        md_safe_inline(&inv.engagement_name),
        md_safe_inline(&inv.period_label),
        md_safe_inline(&inv.status),
        md_safe_inline(&inv.payment_terms),
        md_safe_inline(&inv.currency)
    );
    if let Some(c) = client.primary_contact() {
        let cname = md_safe_inline(&c.name);
        let cemail = md_safe_inline(&c.email);
        let contact_line = if cemail.is_empty() {
            cname
        } else if cname.is_empty() {
            cemail
        } else {
            format!("{cname} ({cemail})")
        };
        md.push_str(&format!("Primary Contact: {contact_line}\n"));
    }
    md.push_str("\n## Line Items\n\n");
    if inv.line_items.is_empty() {
        md.push_str("No billable line items recorded for this period.\n\n");
    } else {
        md.push_str("| Kind | Description | Qty | Unit | Rate | Amount |\n");
        md.push_str("| --- | --- | ---: | --- | ---: | ---: |\n");
        for li in &inv.line_items {
            md.push_str(&format!(
                "| {} | {} | {:.2} | {} | {:.2} | {:.2} |\n",
                md_safe_inline(&li.kind),
                md_safe_inline(&li.description),
                li.quantity,
                md_safe_inline(&li.unit_label),
                li.unit_price_usd,
                li.amount_usd
            ));
        }
        md.push('\n');
    }
    md.push_str(&format!(
        "## Totals\n\n\
         Subtotal: {:.2} {}\n\
         Tax ({:.2}%): {:.2} {}\n\
         Total Due: {:.2} {}\n",
        inv.subtotal_usd,
        inv.currency,
        inv.tax_rate_pct,
        inv.tax_amount_usd,
        inv.currency,
        inv.total_usd,
        inv.currency
    ));
    if !inv.notes.is_empty() {
        md.push_str(&format!("\n## Notes\n\n{}\n", inv.notes));
    }
    md
}

fn render_invoice_xlsx(inv: &InvoiceRecord) -> Vec<u8> {
    let summary_rows = vec![
        vec!["Field".to_string(), "Value".to_string()],
        vec!["Invoice Number".to_string(), inv.invoice_number.clone()],
        vec!["Client".to_string(), inv.client_name.clone()],
        vec!["Engagement".to_string(), inv.engagement_name.clone()],
        vec!["Period".to_string(), inv.period_label.clone()],
        vec!["Status".to_string(), inv.status.clone()],
        vec!["Currency".to_string(), inv.currency.clone()],
        vec!["Payment Terms".to_string(), inv.payment_terms.clone()],
        vec!["Subtotal".to_string(), format!("{:.2}", inv.subtotal_usd)],
        vec![
            format!("Tax ({:.2}%)", inv.tax_rate_pct),
            format!("{:.2}", inv.tax_amount_usd),
        ],
        vec!["Total".to_string(), format!("{:.2}", inv.total_usd)],
    ];
    let mut item_rows = vec![vec![
        "Kind".to_string(),
        "Description".to_string(),
        "Qty".to_string(),
        "Unit".to_string(),
        "Unit Price".to_string(),
        "Amount".to_string(),
    ]];
    for li in &inv.line_items {
        item_rows.push(vec![
            li.kind.clone(),
            li.description.clone(),
            format!("{:.2}", li.quantity),
            li.unit_label.clone(),
            format!("{:.2}", li.unit_price_usd),
            format!("{:.2}", li.amount_usd),
        ]);
    }
    let sheets = [
        crate::docs::ExportSheet {
            name: "Summary".to_string(),
            rows: summary_rows,
            totals_row: false,
        },
        crate::docs::ExportSheet {
            name: "Line Items".to_string(),
            rows: item_rows,
            totals_row: true,
        },
    ];
    crate::docs::sheets_to_xlsx(&sheets, &format!("Invoice {}", inv.invoice_number))
}

pub fn generate_invoice(
    root_data_dir: &Path,
    cfg: &Config,
    person_id: &str,
    body: &Value,
) -> Result<InvoiceRecord, (u16, String)> {
    if !body.is_object() {
        return Err((400, "request body must be a JSON object".to_string()));
    }
    let engagement_id = body["engagement_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "engagement_id is required".to_string()))?
        .to_string();

    let store = load_clients_store(root_data_dir);
    let Some(eng) = store.engagements.iter().find(|e| e.id == engagement_id).cloned() else {
        return Err((404, "engagement not found".to_string()));
    };
    let Some(client) = store.clients.iter().find(|c| c.id == eng.client_id).cloned() else {
        return Err((404, "client not found".to_string()));
    };
    let req_client_id = body["client_id"].as_str().map(str::trim).unwrap_or("");
    if !req_client_id.is_empty() && req_client_id != eng.client_id {
        return Err((
            400,
            format!(
                "client_id '{req_client_id}' does not match engagement's client '{}'",
                eng.client_id
            ),
        ));
    }

    let ts = now_millis();
    let default_period = {
        let d = date_string_local(ts);
        d.chars().take(7).collect::<String>()
    };
    let period_label = body["period_label"]
        .as_str()
        .map(|s| clean_single_line(s, 64))
        .filter(|s| !s.is_empty())
        .unwrap_or(default_period);
    let include_llm_cost = body["include_llm_cost"].as_bool().unwrap_or(true);
    let include_time_entries = body["include_time_entries"].as_bool().unwrap_or(true);
    let include_already_invoiced = body["include_invoiced"].as_bool().unwrap_or(false);
    let notes = clean_multiline_md(body["notes"].as_str().unwrap_or(""), 4096);

    let export_formats: Vec<String> = match body.get("export_formats") {
        Some(v) if !v.is_null() => {
            let Some(arr) = v.as_array() else {
                return Err((400, "export_formats must be an array".to_string()));
            };
            let mut fmts = Vec::new();
            for item in arr {
                let f = item
                    .as_str()
                    .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
                    .unwrap_or_default();
                if !matches!(f.as_str(), "pdf" | "xlsx" | "json") {
                    return Err((
                        400,
                        format!("unsupported invoice export format '{f}' (use pdf, xlsx, or json)"),
                    ));
                }
                if !fmts.contains(&f) {
                    fmts.push(f);
                }
            }
            fmts
        }
        _ => vec!["pdf".to_string(), "xlsx".to_string(), "json".to_string()],
    };

    with_records_lock(Path::new(""), || {
        let mut invoices = load_invoices_unlocked(root_data_dir_or_person(&cfg.data_dir));
        let max_inv_num = invoices
            .iter()
            .filter_map(|inv| {
                inv.invoice_number
                    .strip_prefix("INV-")
                    .and_then(|s| s.parse::<usize>().ok())
            })
            .max()
            .unwrap_or(0);
        let inv_seq = (max_inv_num + 1).max(invoices.len() + 1);
        let id = format!("inv-{ts}-{}", next_seq());
        let invoice_number = format!("INV-{inv_seq:04}");

        let mut line_items: Vec<InvoiceLineItem> = Vec::new();
        let mut billed_entry_ids: Vec<String> = Vec::new();

        if include_llm_cost {
            let ledger = load_usage_ledger_unlocked(&cfg.data_dir);
            let mut runs = 0u64;
            let mut total_tokens = 0u64;
            let mut llm_cost = 0.0f64;
            for e in ledger {
                if e.engagement_id.as_deref() != Some(eng.id.as_str()) {
                    continue;
                }
                if let Some(ps) = eng.period_start_ms {
                    if e.ts_ms < ps {
                        continue;
                    }
                }
                if let Some(pe) = eng.period_end_ms {
                    if e.ts_ms > pe {
                        continue;
                    }
                }
                runs = runs.saturating_add(1);
                total_tokens = total_tokens.saturating_add(e.usage.total_tokens);
                llm_cost = saturating_add_non_neg_f64(llm_cost, e.usage.cost_usd, round_usd_8);
            }
            if runs > 0 && llm_cost > 0.0 {
                let rounded = round_4(llm_cost);
                line_items.push(InvoiceLineItem {
                    kind: "llm_usage".to_string(),
                    description: format!(
                        "AI Agent Compute & Token Usage ({runs} run{}, {total_tokens} tokens)",
                        if runs == 1 { "" } else { "s" }
                    ),
                    quantity: 1.0,
                    unit_label: "period".to_string(),
                    unit_price_usd: rounded,
                    amount_usd: rounded,
                    source_id: None,
                });
            }
        }

        let mut all_time_entries = load_time_entries_unlocked(&cfg.data_dir);
        if include_time_entries {
            let active_invoice_ids: std::collections::HashSet<&str> = invoices
                .iter()
                .filter(|inv| inv.status != "void")
                .map(|inv| inv.id.as_str())
                .collect();
            for te in &all_time_entries {
                if te.engagement_id != eng.id || !te.billable {
                    continue;
                }
                if !include_already_invoiced {
                    if let Some(ref inv_id) = te.invoiced_invoice_id {
                        if active_invoice_ids.contains(inv_id.as_str()) {
                            continue;
                        }
                    }
                }
                if let Some(ps) = eng.period_start_ms {
                    if te.ts_ms < ps {
                        continue;
                    }
                }
                if let Some(pe) = eng.period_end_ms {
                    if te.ts_ms > pe {
                        continue;
                    }
                }
                let (qty, unit, unit_price) = if te.kind == "time" {
                    (round_4(te.hours), "hrs".to_string(), round_4(te.rate_usd))
                } else {
                    (1.0, "ea".to_string(), round_4(te.amount_usd))
                };
                line_items.push(InvoiceLineItem {
                    kind: te.kind.clone(),
                    description: te.description.clone(),
                    quantity: qty,
                    unit_label: unit,
                    unit_price_usd: unit_price,
                    amount_usd: round_4(te.amount_usd),
                    source_id: Some(te.id.clone()),
                });
                billed_entry_ids.push(te.id.clone());
            }
        }

        let subtotal_usd = round_2(line_items.iter().map(|li| li.amount_usd).sum::<f64>());
        let tax_rate_pct = client.tax_rate_pct;
        let tax_amount_usd = round_2(subtotal_usd.max(0.0) * (tax_rate_pct / 100.0));
        let total_usd = round_2(subtotal_usd + tax_amount_usd);

        let mut invoice = InvoiceRecord {
            id: id.clone(),
            invoice_number: invoice_number.clone(),
            person_id: person_id.to_string(),
            client_id: client.id.clone(),
            client_name: client.name.clone(),
            engagement_id: eng.id.clone(),
            engagement_name: eng.name.clone(),
            period_label: period_label.clone(),
            currency: client.billing_currency.clone(),
            payment_terms: client.payment_terms.clone(),
            status: "draft".to_string(),
            line_items,
            subtotal_usd,
            tax_rate_pct,
            tax_amount_usd,
            total_usd,
            include_llm_cost,
            include_time_entries,
            deliverable_paths: Vec::new(),
            notes,
            created_ms: ts,
            updated_ms: ts,
            issued_ms: None,
            paid_ms: None,
            voided_ms: None,
        };

        let deliverables_dir = if eng.workspace_prefix.is_empty() {
            format!("deliverables/{}/invoices", eng.id)
        } else {
            format!("{}/deliverables/invoices", eng.workspace_prefix)
        };
        let period_slug = slugify(&period_label);
        let base_name = format!(
            "{}-{}",
            invoice_number.to_ascii_lowercase(),
            if period_slug.is_empty() { "period" } else { &period_slug }
        );

        let brand_hdr = (!client.brand_header.trim().is_empty())
            .then_some(client.brand_header.trim());
        let md_text = render_invoice_markdown(&invoice, &client);

        let mut pending_writes: Vec<(PathBuf, String, Vec<u8>)> = Vec::with_capacity(export_formats.len());
        for fmt in &export_formats {
            let rel = format!("{deliverables_dir}/{base_name}.{fmt}");
            let unresolved = sandbox_path_resolving(&cfg.workspace_dir, &rel, false)
                .map_err(|e| (403, e))?;
            if sandbox_path_resolving(&cfg.workspace_dir, &rel, true).is_err()
                || unresolved
                    .symlink_metadata()
                    .is_ok_and(|md| md.file_type().is_symlink())
            {
                return Err((403, format!("cannot write invoice deliverable across symlink: {rel}")));
            }
            invoice.deliverable_paths.push(rel.clone());
            let bytes: Vec<u8> = match fmt.as_str() {
                "pdf" => crate::docs::markdown_to_pdf(
                    &md_text,
                    &format!("Invoice {}", invoice.invoice_number),
                    brand_hdr,
                ),
                "xlsx" => render_invoice_xlsx(&invoice),
                _ => serde_json::to_vec_pretty(&invoice.to_json())
                    .map_err(|e| (500, format!("serialize invoice json: {e}")))?,
            };
            pending_writes.push((unresolved, rel, bytes));
        }

        let orig_time_entries = if !billed_entry_ids.is_empty() {
            let prev = all_time_entries.clone();
            for te in &mut all_time_entries {
                if billed_entry_ids.contains(&te.id) {
                    te.invoiced_invoice_id = Some(id.clone());
                }
            }
            Some(prev)
        } else {
            None
        };

        let mut written_paths: Vec<PathBuf> = Vec::with_capacity(pending_writes.len());
        for (dest, rel, bytes) in pending_writes {
            let existed = dest.exists();
            if let Err(e) = crate::tools::atomic_write_bytes(&dest, &bytes) {
                for p in written_paths {
                    let _ = std::fs::remove_file(p);
                }
                return Err((500, format!("write invoice {rel}: {e}")));
            }
            if !existed {
                written_paths.push(dest);
            }
        }

        if orig_time_entries.is_some() {
            if let Err(e) = save_time_entries_unlocked(&cfg.data_dir, &all_time_entries) {
                for p in written_paths {
                    let _ = std::fs::remove_file(p);
                }
                return Err((500, e));
            }
        }

        invoices.push(invoice.clone());
        if let Err(e) = save_invoices_unlocked(&cfg.data_dir, &invoices) {
            if let Some(prev) = orig_time_entries {
                let _ = save_time_entries_unlocked(&cfg.data_dir, &prev);
            }
            for p in written_paths {
                let _ = std::fs::remove_file(p);
            }
            return Err((500, e));
        }
        Ok(invoice)
    })
}

fn root_data_dir_or_person(person_data_dir: &Path) -> &Path {
    person_data_dir
}

pub fn update_invoice_status(
    person_data_dir: &Path,
    invoice_id: &str,
    body: &Value,
) -> Result<InvoiceRecord, (u16, String)> {
    let Some(obj) = body.as_object() else {
        return Err((400, "request body must be a JSON object".to_string()));
    };
    let target_id = invoice_id.trim();
    if target_id.is_empty() {
        return Err((404, "invoice not found".to_string()));
    }
    let next_status = obj
        .get("status")
        .and_then(|x| x.as_str())
        .map(|s| s.trim().to_ascii_lowercase());
    if let Some(ref st) = next_status {
        if !matches!(st.as_str(), "draft" | "issued" | "paid" | "void") {
            return Err((
                400,
                "status must be draft, issued, paid, or void".to_string(),
            ));
        }
    }

    with_records_lock(Path::new(""), || {
        let mut invoices = load_invoices_unlocked(person_data_dir);
        let Some(inv) = invoices.iter_mut().find(|i| i.id == target_id) else {
            return Err((404, "invoice not found".to_string()));
        };
        let ts = now_millis();
        let mut became_void = false;
        if let Some(ref st) = next_status {
            if st != &inv.status {
                let allowed = matches!(
                    (inv.status.as_str(), st.as_str()),
                    ("draft", "issued")
                        | ("draft", "void")
                        | ("issued", "paid")
                        | ("issued", "void")
                        | ("paid", "void")
                );
                if !allowed {
                    return Err((
                        409,
                        format!(
                            "cannot transition invoice from '{}' to '{}' (allowed lifecycle: draft -> issued -> paid -> void)",
                            inv.status, st
                        ),
                    ));
                }
                inv.status = st.clone();
                match st.as_str() {
                    "issued" => inv.issued_ms = Some(ts),
                    "paid" => inv.paid_ms = Some(ts),
                    "void" => {
                        inv.voided_ms = Some(ts);
                        became_void = true;
                    }
                    _ => {}
                }
            }
        }
        if let Some(notes_val) = obj.get("notes") {
            inv.notes = clean_multiline_md(notes_val.as_str().unwrap_or(""), 4096);
        }
        inv.updated_ms = ts;
        let updated = inv.clone();
        save_invoices_unlocked(person_data_dir, &invoices).map_err(|e| (500, e))?;

        if became_void {
            let mut entries = load_time_entries_unlocked(person_data_dir);
            let mut changed = false;
            for te in &mut entries {
                if te.invoiced_invoice_id.as_deref() == Some(target_id) {
                    te.invoiced_invoice_id = None;
                    changed = true;
                }
            }
            if changed {
                save_time_entries_unlocked(person_data_dir, &entries).map_err(|e| (500, e))?;
            }
        }
        Ok(updated)
    })
}

#[derive(Clone, Debug)]
pub struct EngagementBudgetStatus {
    pub llm_cost_usd: f64,
    pub billable_hours: f64,
    pub time_amount_usd: f64,
    pub expense_amount_usd: f64,
    pub adjustment_amount_usd: f64,
    pub unbilled_amount_usd: f64,
    pub invoiced_total_usd: f64,
    pub rollover_hours_carried: f64,
    pub effective_retainer_hours: f64,
    pub remaining_hours: f64,
    pub total_burn_usd: f64,
    pub remaining_budget_usd: f64,
    pub burn_pct: f64,
}

impl EngagementBudgetStatus {
    pub fn to_json(&self, eng: &EngagementRecord) -> Value {
        json!({
            "retainer_hours": round_4(eng.retainer_hours),
            "retainer_budget_usd": round_4(eng.retainer_budget_usd),
            "hourly_rate_usd": round_4(eng.hourly_rate_usd),
            "rollover_mode": eng.rollover_mode,
            "rollover_hours_carried": round_4(self.rollover_hours_carried),
            "effective_retainer_hours": round_4(self.effective_retainer_hours),
            "billable_hours": round_4(self.billable_hours),
            "remaining_hours": round_4(self.remaining_hours),
            "llm_cost_usd": round_usd_8(self.llm_cost_usd),
            "time_amount_usd": round_4(self.time_amount_usd),
            "expense_amount_usd": round_4(self.expense_amount_usd),
            "adjustment_amount_usd": round_4(self.adjustment_amount_usd),
            "unbilled_amount_usd": round_4(self.unbilled_amount_usd),
            "invoiced_total_usd": round_2(self.invoiced_total_usd),
            "total_burn_usd": round_4(self.total_burn_usd),
            "remaining_budget_usd": round_4(self.remaining_budget_usd),
            "burn_pct": round_2(self.burn_pct),
        })
    }
}

pub fn compute_engagement_budget_status(
    root_data_dir: &Path,
    person_data_dir: &Path,
    eng: &EngagementRecord,
) -> EngagementBudgetStatus {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !dirs.iter().any(|existing| existing == &p) {
            dirs.push(p);
        }
    };
    push_unique(person_data_dir.to_path_buf());
    push_unique(root_data_dir.to_path_buf());
    let people_dir = root_data_dir.join("people");
    if let Ok(rd) = std::fs::read_dir(&people_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                push_unique(p);
            }
        }
    }

    let mut llm_cost_usd = 0.0f64;
    for dir in &dirs {
        for e in load_usage_ledger(dir) {
            if e.engagement_id.as_deref() != Some(eng.id.as_str()) {
                continue;
            }
            if let Some(ps) = eng.period_start_ms {
                if e.ts_ms < ps {
                    continue;
                }
            }
            if let Some(pe) = eng.period_end_ms {
                if e.ts_ms > pe {
                    continue;
                }
            }
            llm_cost_usd = saturating_add_non_neg_f64(llm_cost_usd, e.usage.cost_usd, round_usd_8);
        }
    }

    let time_entries = load_time_entries(person_data_dir);
    let invoices = load_invoices(person_data_dir);
    let active_inv_ids: std::collections::HashSet<&str> = invoices
        .iter()
        .filter(|i| i.status != "void")
        .map(|i| i.id.as_str())
        .collect();

    let mut billable_hours = 0.0f64;
    let mut prior_hours = 0.0f64;
    let mut has_prior_entries = false;
    let mut time_amount_usd = 0.0f64;
    let mut expense_amount_usd = 0.0f64;
    let mut adjustment_amount_usd = 0.0f64;
    let mut unbilled_amount_usd = 0.0f64;

    for te in &time_entries {
        if te.engagement_id != eng.id {
            continue;
        }
        if let Some(ps) = eng.period_start_ms {
            if te.ts_ms < ps {
                if te.billable && te.kind == "time" {
                    prior_hours += te.hours;
                    has_prior_entries = true;
                }
                continue;
            }
        }
        if let Some(pe) = eng.period_end_ms {
            if te.ts_ms > pe {
                continue;
            }
        }
        if te.billable {
            match te.kind.as_str() {
                "time" => {
                    billable_hours += te.hours;
                    time_amount_usd += te.amount_usd;
                }
                "expense" => {
                    expense_amount_usd += te.amount_usd;
                }
                "adjustment" => {
                    adjustment_amount_usd += te.amount_usd;
                }
                _ => {}
            }
            let already_invoiced = te
                .invoiced_invoice_id
                .as_deref()
                .is_some_and(|iid| active_inv_ids.contains(iid));
            if !already_invoiced {
                unbilled_amount_usd += te.amount_usd;
            }
        }
    }

    let invoiced_total_usd: f64 = invoices
        .iter()
        .filter(|i| i.engagement_id == eng.id && i.status != "void")
        .map(|i| i.total_usd)
        .sum();

    let rollover_hours_carried = if eng.rollover_mode == "carry_hours"
        && eng.retainer_hours > 0.0
        && eng.period_start_ms.is_some()
        && has_prior_entries
    {
        round_4((eng.retainer_hours - prior_hours).max(0.0))
    } else {
        0.0
    };

    let effective_retainer_hours = round_4(eng.retainer_hours + rollover_hours_carried);
    let remaining_hours = if effective_retainer_hours > 0.0 {
        round_4((effective_retainer_hours - billable_hours).max(0.0))
    } else {
        0.0
    };
    let total_burn_usd = round_4(
        (llm_cost_usd + time_amount_usd + expense_amount_usd + adjustment_amount_usd).max(0.0),
    );
    let remaining_budget_usd = if eng.retainer_budget_usd > 0.0 {
        round_4((eng.retainer_budget_usd - total_burn_usd).max(0.0))
    } else {
        0.0
    };
    let burn_pct = if eng.retainer_budget_usd > 0.0 {
        round_2((total_burn_usd / eng.retainer_budget_usd) * 100.0)
    } else {
        0.0
    };

    EngagementBudgetStatus {
        llm_cost_usd: round_usd_8(llm_cost_usd),
        billable_hours: round_4(billable_hours),
        time_amount_usd: round_4(time_amount_usd),
        expense_amount_usd: round_4(expense_amount_usd),
        adjustment_amount_usd: round_4(adjustment_amount_usd),
        unbilled_amount_usd: round_4(unbilled_amount_usd),
        invoiced_total_usd: round_2(invoiced_total_usd),
        rollover_hours_carried,
        effective_retainer_hours,
        remaining_hours,
        total_burn_usd,
        remaining_budget_usd,
        burn_pct,
    }
}

pub fn compute_engagement_context(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person_id: &str,
    engagement_id: &str,
) -> Result<Value, (u16, String)> {
    let store = load_clients_store(root_data_dir);
    let Some(eng) = store
        .engagements
        .iter()
        .find(|e| e.id == engagement_id.trim())
        .cloned()
    else {
        return Err((404, "engagement not found".to_string()));
    };
    let client = store.clients.iter().find(|c| c.id == eng.client_id).cloned();
    let is_active = store.active_engagement_by_person.get(person_id) == Some(&eng.id);
    let budget = compute_engagement_budget_status(root_data_dir, person_data_dir, &eng);
    let entries: Vec<Value> = load_time_entries(person_data_dir)
        .into_iter()
        .filter(|e| e.engagement_id == eng.id)
        .rev()
        .take(25)
        .map(|e| e.to_json())
        .collect();
    let invoices: Vec<Value> = load_invoices(person_data_dir)
        .into_iter()
        .filter(|i| i.engagement_id == eng.id)
        .map(|i| i.to_json())
        .collect();
    Ok(json!({
        "person_id": person_id,
        "is_active": is_active,
        "engagement": eng.to_json(),
        "client": client.as_ref().map(ClientRecord::to_json),
        "primary_contact": client.as_ref().and_then(|c| c.primary_contact().map(ClientContact::to_json)),
        "workspace_prefix": eng.workspace_prefix,
        "sow_rules": eng.sow_rules,
        "rollover_mode": eng.rollover_mode,
        "retainer": budget.to_json(&eng),
        "recent_time_entries": entries,
        "invoices": invoices,
    }))
}

#[cfg(test)]
mod load_array_tests {
    use super::*;

    fn unique_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ergon-load-array-{tag}-{}-{}",
            std::process::id(),
            next_seq()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn corrupt_file_is_backed_aside_and_loads_empty() {
        let dir = unique_dir("corrupt");
        let path = dir.join("decisions.json");
        let original = b"{not json";
        std::fs::write(&path, original).unwrap();

        assert!(load_array(&path, "decisions").is_empty());
        assert!(!path.exists(), "corrupt file should be renamed aside");
        let backup = dir.join("decisions.json.bak");
        assert_eq!(std::fs::read(&backup).unwrap(), original);

        // A later save creates a fresh file without destroying the backup.
        save_array(&path, "decisions", &[json!({ "id": "d1" })]);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["decisions"].as_array().unwrap().len(), 1);
        assert_eq!(std::fs::read(&backup).unwrap(), original);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_loads_empty_without_backup() {
        let dir = unique_dir("missing");
        let path = dir.join("decisions.json");

        assert!(load_array(&path, "decisions").is_empty());
        assert!(!path.exists());
        assert!(!dir.join("decisions.json.bak").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod today_tests {
    use super::*;

    #[test]
    fn the_agents_today_is_the_persons_not_the_servers() {
        let dir = std::env::temp_dir().join(format!("ergon-today-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ms = 1_796_605_200_000; // 2026-12-07 01:00 UTC
        note_person_offset(&dir, -300);
        let line = today_line(&dir, ms);
        assert!(line.starts_with("Today is Sunday, 2026-12-06 (their clock is UTC-05:00). The next Sundays: 2026-12-13, "), "{line}");
        assert!(line.contains(" 2027-01-03, 2027-01-10, ") && line.ends_with(" 2027-02-14.\n"), "{line}");
        note_person_offset(&dir, 9_999); // not a time zone: ignored
        note_person_offset(&dir, 330);
        assert!(today_line(&dir, ms).starts_with("Today is Monday, 2026-12-07 (their clock is UTC+05:30)."));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
