//! Atomic (`0600`) swarm storage: `board.jsonl`, `members.json`, `plan.json` (CAS),
//! `meta.json`, and `O_NOFOLLOW`-confined `captures/<worker>/*.{png,webp}`.

use crate::records::now_millis;
use crate::swarm::channels::{self, strip_code_spans};
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

const MAX_CAPTURE_BYTES: u64 = 16 * 1024 * 1024;

static IO_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();

pub fn swarm_io_lock(swarm_dir: &Path) -> Arc<Mutex<()>> {
    let map = IO_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = swarm_dir
        .canonicalize()
        .unwrap_or_else(|_| swarm_dir.to_path_buf());
    let mut guard = map.lock().unwrap_or_else(|p| p.into_inner());
    guard
        .entry(key)
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

pub fn validate_safe_id(raw: &str, label: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 96 {
        return Err(format!("invalid {label}: length must be 1..=96"));
    }
    if s.contains("..")
        || s.contains('/')
        || s.contains('\\')
        || s.bytes().any(|b| b == 0 || b < 0x20)
    {
        return Err(format!("invalid {label}: contains disallowed characters"));
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("invalid {label}: disallowed punctuation"));
    }
    Ok(s.to_string())
}

pub fn person_swarms_dir(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("swarms")
}

pub fn person_swarm_dir(person_data_dir: &Path, swarm_id: &str) -> Result<PathBuf, String> {
    let id = validate_safe_id(swarm_id, "swarm_id")?;
    Ok(person_swarms_dir(person_data_dir).join(id))
}

pub fn ticket_swarm_dir(root_data_dir: &Path, ticket_id: &str) -> Result<PathBuf, String> {
    let id = validate_safe_id(ticket_id, "ticket_id")?;
    Ok(root_data_dir
        .join("management")
        .join("tickets")
        .join(id)
        .join("swarm"))
}

pub fn board_path(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("board.jsonl")
}

pub fn members_path(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("members.json")
}

pub fn plan_path(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("plan.json")
}

pub fn meta_path(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("meta.json")
}

pub fn captures_dir(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("captures")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureRef {
    pub worker: String,
    pub file: String,
    pub url: String,
    pub caption: String,
    pub ts_ms: u64,
}

impl CaptureRef {
    pub fn to_json(&self) -> Value {
        json!({
            "worker": self.worker,
            "file": self.file,
            "url": self.url,
            "caption": self.caption,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let worker = v["worker"].as_str()?.to_string();
        let file = v["file"].as_str()?.to_string();
        let url = v["url"].as_str()?.to_string();
        Some(Self {
            worker,
            file,
            url,
            caption: v["caption"].as_str().unwrap_or("").to_string(),
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoardMessage {
    pub seq: u64,
    pub ts_ms: u64,
    pub agent: String,
    pub channel: String,
    pub kind: String, // "post" | "brief" | "control"
    pub text: String,
    pub captures: Vec<CaptureRef>,
}

impl BoardMessage {
    pub fn to_json(&self) -> Value {
        let mut obj = json!({
            "seq": self.seq,
            "ts_ms": self.ts_ms,
            "agent": self.agent,
            "channel": self.channel,
            "kind": self.kind,
            "text": self.text,
        });
        if !self.captures.is_empty() {
            obj["captures"] = Value::Array(self.captures.iter().map(CaptureRef::to_json).collect());
        }
        obj
    }

    pub fn to_sse_json(&self, swarm_id: &str) -> Value {
        let mut obj = self.to_json();
        obj["swarm_id"] = json!(swarm_id);
        obj
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let seq = v["seq"].as_u64()?;
        let captures = v["captures"]
            .as_array()
            .map(|a| a.iter().filter_map(CaptureRef::from_json).collect())
            .unwrap_or_default();
        Some(Self {
            seq,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            agent: v["agent"].as_str().unwrap_or("coordinator").to_string(),
            channel: v["channel"].as_str().unwrap_or("main").to_string(),
            kind: v["kind"].as_str().unwrap_or("post").to_string(),
            text: v["text"].as_str().unwrap_or("").to_string(),
            captures,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SwarmMember {
    pub role: String,
    pub added_by: String,
    pub model: String,
    pub state: String,     // "waiting" | "working" | "stopped" | "killed"
    pub wake_mode: String, // "mentions" | "any"
    pub wait_since: u64,
    pub last_read_seq: u64,
    pub last_post_seq: u64,
    pub last_post_ms: u64,
    pub channels: Vec<String>,
    pub workspace_mode: String, // "inherit" | "share" | "branch"
    pub workspace_path: String,
    pub capability_scope: Value,
    pub thread_id: String,
    pub forked_from: Option<String>,
    pub last_error: Option<String>,
}

impl SwarmMember {
    pub fn to_json(&self) -> Value {
        let mut obj = json!({
            "role": self.role,
            "added_by": self.added_by,
            "model": self.model,
            "state": self.state,
            "wake_mode": self.wake_mode,
            "wait_since": self.wait_since,
            "last_read_seq": self.last_read_seq,
            "last_post_seq": self.last_post_seq,
            "last_post_ms": self.last_post_ms,
            "channels": self.channels,
            "workspace_mode": self.workspace_mode,
            "workspace_path": self.workspace_path,
            "capability_scope": self.capability_scope,
            "thread_id": self.thread_id,
        });
        if let Some(ref f) = self.forked_from {
            obj["forked_from"] = json!(f);
        }
        if let Some(ref err) = self.last_error {
            obj["last_error"] = json!(err);
        }
        obj
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let obj = v.as_object()?;
        let channels = obj
            .get("channels")
            .and_then(|c| c.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            role: obj
                .get("role")
                .and_then(|x| x.as_str())
                .unwrap_or("worker")
                .to_string(),
            added_by: obj
                .get("added_by")
                .and_then(|x| x.as_str())
                .unwrap_or("coordinator")
                .to_string(),
            model: obj
                .get("model")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            state: obj
                .get("state")
                .and_then(|x| x.as_str())
                .unwrap_or("waiting")
                .to_string(),
            wake_mode: obj
                .get("wake_mode")
                .and_then(|x| x.as_str())
                .unwrap_or("mentions")
                .to_string(),
            wait_since: obj.get("wait_since").and_then(|x| x.as_u64()).unwrap_or(0),
            last_read_seq: obj
                .get("last_read_seq")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            last_post_seq: obj
                .get("last_post_seq")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            last_post_ms: obj
                .get("last_post_ms")
                .and_then(|x| x.as_u64())
                .unwrap_or(0),
            channels,
            workspace_mode: obj
                .get("workspace_mode")
                .and_then(|x| x.as_str())
                .unwrap_or("inherit")
                .to_string(),
            workspace_path: obj
                .get("workspace_path")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            capability_scope: obj.get("capability_scope").cloned().unwrap_or(Value::Null),
            thread_id: obj
                .get("thread_id")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            forked_from: obj
                .get("forked_from")
                .and_then(|x| x.as_str())
                .map(str::to_string),
            last_error: obj
                .get("last_error")
                .and_then(|x| x.as_str())
                .map(str::to_string),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanGoal {
    pub title: String,
    pub line: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanThread {
    pub id: String,
    pub title: String,
    pub goal: String,
    pub tasks: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwarmPlan {
    pub version: u64,
    pub goal: PlanGoal,
    pub tasks: BTreeMap<String, String>,
    pub threads: Vec<PlanThread>,
}

impl SwarmPlan {
    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "goal": {
                "title": self.goal.title,
                "line": self.goal.line,
            },
            "tasks": self.tasks,
            "threads": self.threads.iter().map(|t| json!({
                "id": t.id,
                "title": t.title,
                "goal": t.goal,
                "tasks": t.tasks,
            })).collect::<Vec<_>>(),
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let version = v["version"].as_u64().unwrap_or(0);
        let goal = PlanGoal {
            title: v["goal"]["title"].as_str().unwrap_or("").to_string(),
            line: v["goal"]["line"].as_str().unwrap_or("").to_string(),
        };
        let mut tasks = BTreeMap::new();
        if let Some(obj) = v["tasks"].as_object() {
            for (k, val) in obj {
                if let Some(lbl) = val.as_str() {
                    tasks.insert(k.clone(), lbl.to_string());
                }
            }
        }
        let threads = v["threads"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .take(6)
                    .enumerate()
                    .map(|(idx, t)| PlanThread {
                        id: t["id"]
                            .as_str()
                            .filter(|s| !s.trim().is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("t-{}", idx + 1)),
                        title: t["title"].as_str().unwrap_or("").to_string(),
                        goal: t["goal"].as_str().unwrap_or("").to_string(),
                        tasks: t["tasks"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|x| x.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            version,
            goal,
            tasks,
            threads,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SwarmMeta {
    pub swarm_id: String,
    pub title: String,
    pub person_id: String,
    pub ticket_id: Option<String>,
    pub status: String, // "active" | "done" | "killed"
    pub head_seq: u64,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl SwarmMeta {
    pub fn to_json(&self) -> Value {
        let mut obj = json!({
            "swarm_id": self.swarm_id,
            "title": self.title,
            "person_id": self.person_id,
            "status": self.status,
            "head_seq": self.head_seq,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        });
        if let Some(ref tid) = self.ticket_id {
            obj["ticket_id"] = json!(tid);
        }
        obj
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let swarm_id = v["swarm_id"].as_str()?.to_string();
        Some(Self {
            swarm_id,
            title: v["title"].as_str().unwrap_or("").to_string(),
            person_id: v["person_id"].as_str().unwrap_or("default").to_string(),
            ticket_id: v["ticket_id"].as_str().map(str::to_string),
            status: v["status"].as_str().unwrap_or("active").to_string(),
            head_seq: v["head_seq"].as_u64().unwrap_or(0),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

pub fn load_board_unlocked(swarm_dir: &Path) -> Vec<BoardMessage> {
    let path = board_path(swarm_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut msgs = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
            if let Some(m) = BoardMessage::from_json(&v) {
                msgs.push(m);
            }
        }
    }
    msgs
}

pub fn save_board_unlocked(swarm_dir: &Path, msgs: &[BoardMessage]) -> Result<(), String> {
    let mut buf = String::new();
    for m in msgs {
        let line = serde_json::to_string(&m.to_json())
            .map_err(|e| format!("serialize board message: {e}"))?;
        buf.push_str(&line);
        buf.push('\n');
    }
    atomic_write_bytes_with_mode(&board_path(swarm_dir), buf.as_bytes(), Some(0o600))
        .map_err(|e| format!("save board.jsonl: {e}"))
}

pub fn load_board(swarm_dir: &Path) -> Vec<BoardMessage> {
    let lock = swarm_io_lock(swarm_dir);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    load_board_unlocked(swarm_dir)
}

pub fn load_members_unlocked(swarm_dir: &Path) -> BTreeMap<String, SwarmMember> {
    let path = members_path(swarm_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return BTreeMap::new();
    };
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) else {
        return BTreeMap::new();
    };
    let mut out = BTreeMap::new();
    for (k, v) in map {
        if let Some(m) = SwarmMember::from_json(&v) {
            out.insert(k, m);
        }
    }
    out
}

pub fn save_members_unlocked(
    swarm_dir: &Path,
    members: &BTreeMap<String, SwarmMember>,
) -> Result<(), String> {
    let mut obj = serde_json::Map::new();
    for (k, m) in members {
        obj.insert(k.clone(), m.to_json());
    }
    let bytes = serde_json::to_vec_pretty(&Value::Object(obj))
        .map_err(|e| format!("serialize members.json: {e}"))?;
    atomic_write_bytes_with_mode(&members_path(swarm_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save members.json: {e}"))
}

pub fn load_members(swarm_dir: &Path) -> BTreeMap<String, SwarmMember> {
    let lock = swarm_io_lock(swarm_dir);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    load_members_unlocked(swarm_dir)
}

pub fn load_plan_unlocked(swarm_dir: &Path) -> SwarmPlan {
    let path = plan_path(swarm_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return SwarmPlan::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return SwarmPlan::default();
    };
    SwarmPlan::from_json(&v)
}

pub fn save_plan_unlocked(swarm_dir: &Path, plan: &SwarmPlan) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&plan.to_json())
        .map_err(|e| format!("serialize plan.json: {e}"))?;
    atomic_write_bytes_with_mode(&plan_path(swarm_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save plan.json: {e}"))
}

pub fn load_plan(swarm_dir: &Path) -> SwarmPlan {
    let lock = swarm_io_lock(swarm_dir);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    load_plan_unlocked(swarm_dir)
}

/// Update `plan.json` with CAS (`If-Match` / `expected_version`) validation.
pub fn update_plan_cas(
    swarm_dir: &Path,
    expected_version: Option<u64>,
    payload: &Value,
) -> Result<SwarmPlan, (u16, String)> {
    let lock = swarm_io_lock(swarm_dir);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let current = load_plan_unlocked(swarm_dir);
    if let Some(exp) = expected_version {
        if exp != current.version {
            return Err((
                409,
                format!(
                    "plan version conflict: expected {}, actual {}",
                    exp, current.version
                ),
            ));
        }
    }
    let mut next = SwarmPlan::from_json(payload);
    if next.goal.title.trim().is_empty() && next.goal.line.trim().is_empty() {
        next.goal = current.goal.clone();
    }
    if next.tasks.is_empty() && payload.get("tasks").is_none() {
        next.tasks = current.tasks.clone();
    }
    if next.threads.is_empty() && payload.get("threads").is_none() {
        next.threads = current.threads.clone();
    }
    next.version = current.version.saturating_add(1);
    save_plan_unlocked(swarm_dir, &next).map_err(|e| (500, e))?;
    Ok(next)
}

pub fn parse_if_match_version(raw: Option<&str>) -> Result<Option<u64>, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if s == "*" {
        return Ok(None);
    }
    let stripped = s
        .strip_prefix("W/")
        .unwrap_or(s)
        .trim()
        .trim_matches('"')
        .trim();
    let v = stripped
        .parse::<u64>()
        .map_err(|_| format!("invalid If-Match version '{s}'"))?;
    Ok(Some(v))
}

pub fn load_meta_unlocked(swarm_dir: &Path) -> Option<SwarmMeta> {
    let text = std::fs::read_to_string(meta_path(swarm_dir)).ok()?;
    let v = serde_json::from_str::<Value>(&text).ok()?;
    SwarmMeta::from_json(&v)
}

pub fn save_meta_unlocked(swarm_dir: &Path, meta: &SwarmMeta) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&meta.to_json())
        .map_err(|e| format!("serialize meta.json: {e}"))?;
    atomic_write_bytes_with_mode(&meta_path(swarm_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save meta.json: {e}"))
}

pub fn load_meta(swarm_dir: &Path) -> Option<SwarmMeta> {
    let lock = swarm_io_lock(swarm_dir);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    load_meta_unlocked(swarm_dir)
}

pub fn all_captures(swarm_dir: &Path) -> Vec<CaptureRef> {
    let msgs = load_board(swarm_dir);
    let mut out = Vec::new();
    for m in msgs {
        out.extend(m.captures);
    }
    out
}

/// Ensure a directory exists and contains no symlink along `base` -> `rel_parts`.
fn ensure_no_symlink_dir(base: &Path, parts: &[&str]) -> Result<PathBuf, String> {
    std::fs::create_dir_all(base).map_err(|e| format!("create dir {}: {e}", base.display()))?;
    let mut cur = base.to_path_buf();
    for part in parts {
        cur.push(part);
        if let Ok(md) = cur.symlink_metadata() {
            if md.file_type().is_symlink() {
                return Err(format!("refusing symlink directory {}", cur.display()));
            }
            if !md.is_dir() {
                return Err(format!("expected directory at {}", cur.display()));
            }
        } else {
            std::fs::create_dir(&cur)
                .map_err(|e| format!("create dir {}: {e}", cur.display()))?;
        }
    }
    Ok(cur)
}

/// Open a regular file using `O_NOFOLLOW` on Unix so symlinks cannot be traversed.
fn open_regular_nofollow(path: &Path) -> Result<std::fs::File, (u16, String)> {
    let md = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err((404, "file not found".to_string()))
        }
        Err(e) => return Err((500, format!("stat failed: {e}"))),
    };
    if md.file_type().is_symlink() {
        return Err((403, "symlinks are not allowed".to_string()));
    }
    if !md.is_file() {
        return Err((403, "not a regular file".to_string()));
    }
    if md.len() > MAX_CAPTURE_BYTES {
        return Err((413, "capture exceeds maximum size".to_string()));
    }

    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    opts.open(path).map_err(|e| {
        #[cfg(unix)]
        if e.raw_os_error() == Some(libc::ELOOP) {
            return (403, "symlinks are not allowed".to_string());
        }
        if e.kind() == std::io::ErrorKind::NotFound {
            (404, "file not found".to_string())
        } else {
            (403, format!("cannot open file: {e}"))
        }
    })
}

fn sanitize_capture_filename(raw_name: &str) -> Result<(String, &'static str), String> {
    let trimmed = raw_name.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.bytes().any(|b| b == 0 || b < 0x20)
    {
        return Err(format!("invalid capture filename '{raw_name}'"));
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "png" => "image/png",
        "webp" => "image/webp",
        _ => {
            return Err(format!(
                "unsupported capture extension '.{ext}': only .png and .webp are allowed"
            ))
        }
    };
    let clean: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok((clean, mime))
}

fn cap_words_10(raw: &str) -> String {
    raw.split_whitespace()
        .take(10)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse `Screenshot: <path> | <caption <=10 words>` lines from `text` (outside fenced code blocks),
/// ingesting each `.png`/`.webp` with `O_NOFOLLOW` into `<swarm_dir>/captures/<worker>/`.
pub fn parse_and_ingest_captures(
    swarm_dir: &Path,
    swarm_id: &str,
    worker: &str,
    text: &str,
    seq: u64,
) -> Result<Vec<CaptureRef>, String> {
    let worker_id = if worker == "coordinator" {
        "coordinator".to_string()
    } else {
        channels::validate_worker_name(worker)?
    };
    let cleaned = strip_code_spans(text);
    let mut refs = Vec::new();
    let ts_ms = now_millis();

    for line in cleaned.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("Screenshot:")
            .or_else(|| trimmed.strip_prefix("screenshot:"))
        else {
            continue;
        };
        let (raw_path, raw_caption) = match rest.split_once('|') {
            Some((p, c)) => (p.trim(), c.trim()),
            None => (rest.trim(), ""),
        };
        if raw_path.is_empty() {
            return Err("Screenshot line requires a file path".to_string());
        }
        let src = Path::new(raw_path);
        if src
            .components()
            .any(|c| matches!(c, Component::ParentDir))
        {
            return Err(format!(
                "Screenshot path cannot contain '..' traversal: {raw_path}"
            ));
        }
        let orig_name = src
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| format!("Screenshot path has no filename: {raw_path}"))?;
        let (safe_name, _mime) = sanitize_capture_filename(orig_name)?;

        let mut file = open_regular_nofollow(src).map_err(|(_, msg)| msg)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|e| format!("read capture {}: {e}", src.display()))?;

        let worker_cap_dir = ensure_no_symlink_dir(swarm_dir, &["captures", &worker_id])?;
        let mut final_name = safe_name.clone();
        if worker_cap_dir.join(&final_name).exists() {
            final_name = format!("{seq}-{safe_name}");
        }
        let dest = worker_cap_dir.join(&final_name);
        if let Ok(md) = dest.symlink_metadata() {
            if md.file_type().is_symlink() {
                return Err(format!("refusing symlink destination {}", dest.display()));
            }
        }
        atomic_write_bytes_with_mode(&dest, &bytes, Some(0o600))
            .map_err(|e| format!("save capture {}: {e}", dest.display()))?;

        let caption = truncate(&cap_words_10(raw_caption), 120);
        let url = format!("/api/swarms/{swarm_id}/captures/{worker_id}/{final_name}");
        refs.push(CaptureRef {
            worker: worker_id.clone(),
            file: final_name,
            url,
            caption,
            ts_ms,
        });
    }

    Ok(refs)
}

/// Serve a stored capture (`captures/<worker>/<file>`) with strict path and `O_NOFOLLOW` confinement.
pub fn read_capture_bytes(
    swarm_dir: &Path,
    worker: &str,
    file: &str,
) -> Result<(&'static str, Vec<u8>), (u16, String)> {
    let worker_id = if worker == "coordinator" {
        "coordinator".to_string()
    } else {
        channels::validate_worker_name(worker).map_err(|e| (403, e))?
    };
    let (clean_file, mime) = sanitize_capture_filename(file).map_err(|e| (403, e))?;
    if clean_file != file {
        return Err((403, "invalid capture filename".to_string()));
    }

    let cap_root = captures_dir(swarm_dir);
    if let Ok(md) = cap_root.symlink_metadata() {
        if md.file_type().is_symlink() {
            return Err((403, "symlinks are not allowed".to_string()));
        }
    }
    let worker_dir = cap_root.join(&worker_id);
    if let Ok(md) = worker_dir.symlink_metadata() {
        if md.file_type().is_symlink() {
            return Err((403, "symlinks are not allowed".to_string()));
        }
    }
    let target = worker_dir.join(&clean_file);
    let mut f = open_regular_nofollow(&target)?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes)
        .map_err(|e| (500, format!("read capture failed: {e}")))?;
    Ok((mime, bytes))
}
