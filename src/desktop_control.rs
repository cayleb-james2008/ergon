//! Paired Workstation Nodes registry, strict per-employee desktop control,
//! Admin remote control, and tamper-evident audit logging.
//!
//! Stores:
//! - `<root_data_dir>/company/desktop_nodes.json` (`0600` atomic JSON)
//! - `<root_data_dir>/company/desktop_sessions.json` (`0600` atomic JSON, SHA-256 hash chain)

use crate::desktop_driver;
use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::{auth, tripwire};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const TOKEN_PREFIX: &str = "ergd_";
const DEFAULT_TOKEN_TTL_SECS: u64 = 3600;

/// Valid 4x4 slate-blue PNG for deterministic simulated screenshots.
const SIM_PNG_BYTES: &[u8] = desktop_driver::SIM_PNG_BYTES;

static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn random_hex(bytes_len: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes_len];
    SystemRandom::new()
        .fill(&mut buf)
        .map_err(|_| "OS CSPRNG unavailable".to_string())?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn nodes_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("desktop_nodes.json")
}

pub fn sessions_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("desktop_sessions.json")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimWindow {
    pub id: String,
    pub title: String,
    pub app: String,
    pub focused: bool,
}

impl SimWindow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "app": self.app,
            "focused": self.focused,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            title: v["title"].as_str().unwrap_or("").to_string(),
            app: v["app"].as_str().unwrap_or("").to_string(),
            focused: v["focused"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimDesktopState {
    pub windows: Vec<SimWindow>,
    pub cursor_x: i64,
    pub cursor_y: i64,
    pub scroll_y: i64,
    pub last_typed: String,
    pub last_hotkey: String,
    pub action_count: u64,
}

impl Default for SimDesktopState {
    fn default() -> Self {
        Self {
            windows: vec![
                SimWindow {
                    id: "win-1".to_string(),
                    title: "Workspace Documents".to_string(),
                    app: "Files".to_string(),
                    focused: true,
                },
                SimWindow {
                    id: "win-2".to_string(),
                    title: "Spreadsheet Editor".to_string(),
                    app: "Calc".to_string(),
                    focused: false,
                },
                SimWindow {
                    id: "win-3".to_string(),
                    title: "Terminal".to_string(),
                    app: "Terminal".to_string(),
                    focused: false,
                },
            ],
            cursor_x: 320,
            cursor_y: 240,
            scroll_y: 0,
            last_typed: String::new(),
            last_hotkey: String::new(),
            action_count: 0,
        }
    }
}

impl SimDesktopState {
    pub fn to_json(&self) -> Value {
        json!({
            "windows": self.windows.iter().map(SimWindow::to_json).collect::<Vec<_>>(),
            "cursor_x": self.cursor_x,
            "cursor_y": self.cursor_y,
            "scroll_y": self.scroll_y,
            "last_typed": self.last_typed,
            "last_hotkey": self.last_hotkey,
            "action_count": self.action_count,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        if !v.is_object() {
            return Self::default();
        }
        let windows: Vec<SimWindow> = v["windows"]
            .as_array()
            .map(|arr| arr.iter().filter_map(SimWindow::from_json).collect())
            .filter(|w: &Vec<SimWindow>| !w.is_empty())
            .unwrap_or_else(|| Self::default().windows);
        Self {
            windows,
            cursor_x: v["cursor_x"].as_i64().unwrap_or(320),
            cursor_y: v["cursor_y"].as_i64().unwrap_or(240),
            scroll_y: v["scroll_y"].as_i64().unwrap_or(0),
            last_typed: v["last_typed"].as_str().unwrap_or("").to_string(),
            last_hotkey: v["last_hotkey"].as_str().unwrap_or("").to_string(),
            action_count: v["action_count"].as_u64().unwrap_or(0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNode {
    pub id: String,
    pub name: String,
    pub owner_person_id: String,
    pub os: String,
    pub arch: String,
    pub status: String,
    pub driver: String,
    pub paired_ms: u64,
    pub last_seen_ms: u64,
    pub capabilities: Vec<String>,
    pub pubkey_hex: Option<String>,
    pub x25519_pubkey_hex: Option<String>,
    pub remote_active: bool,
    pub lease_holder: Option<String>,
    pub latency_ms: Option<u64>,
    pub sim_state: SimDesktopState,
}

impl DesktopNode {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "owner_person_id": self.owner_person_id,
            "os": self.os,
            "arch": self.arch,
            "status": self.status,
            "driver": self.driver,
            "paired_ms": self.paired_ms,
            "last_seen_ms": self.last_seen_ms,
            "capabilities": self.capabilities,
            "pubkey_hex": self.pubkey_hex,
            "x25519_pubkey_hex": self.x25519_pubkey_hex,
            "remote_active": self.remote_active,
            "lease_holder": self.lease_holder,
            "latency_ms": self.latency_ms,
            "active_window": self.sim_state.windows.iter().find(|w| w.focused).map(|w| w.title.clone()),
        })
    }

    fn to_storage_json(&self) -> Value {
        let mut v = self.to_json();
        v["sim_state"] = self.sim_state.to_json();
        v
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        if id.is_empty() {
            return None;
        }
        let caps = v["capabilities"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_else(default_capabilities);
        Some(Self {
            id,
            name: v["name"].as_str().unwrap_or("Workstation").to_string(),
            owner_person_id: v["owner_person_id"].as_str().unwrap_or("").to_string(),
            os: v["os"].as_str().unwrap_or(std::env::consts::OS).to_string(),
            arch: v["arch"]
                .as_str()
                .unwrap_or(std::env::consts::ARCH)
                .to_string(),
            status: v["status"].as_str().unwrap_or("online").to_string(),
            driver: v["driver"].as_str().unwrap_or("auto").to_string(),
            paired_ms: v["paired_ms"].as_u64().unwrap_or(0),
            last_seen_ms: v["last_seen_ms"].as_u64().unwrap_or(0),
            capabilities: caps,
            pubkey_hex: v["pubkey_hex"].as_str().map(str::to_string),
            x25519_pubkey_hex: v["x25519_pubkey_hex"].as_str().map(str::to_string),
            remote_active: v["remote_active"].as_bool().unwrap_or(false),
            lease_holder: v["lease_holder"].as_str().map(str::to_string),
            latency_ms: v["latency_ms"].as_u64(),
            sim_state: SimDesktopState::from_json(&v["sim_state"]),
        })
    }
}

fn default_capabilities() -> Vec<String> {
    [
        "screenshot",
        "list_windows",
        "a11y_tree",
        "focus_window",
        "click",
        "double_click",
        "type_text",
        "hotkey",
        "scroll",
        "status",
        "exec.run",
        "fs.read",
        "fs.write",
        "fs.find",
        "diag.bundle",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

#[derive(Clone, Debug)]
struct PairingTokenRecord {
    id: String,
    token_hash: String,
    owner_person_id: String,
    created_by: String,
    label: String,
    created_ms: u64,
    expires_ms: u64,
    used_ms: Option<u64>,
    node_id: Option<String>,
}

impl PairingTokenRecord {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "token_hash": self.token_hash,
            "owner_person_id": self.owner_person_id,
            "created_by": self.created_by,
            "label": self.label,
            "created_ms": self.created_ms,
            "expires_ms": self.expires_ms,
            "used_ms": self.used_ms,
            "node_id": self.node_id,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            token_hash: v["token_hash"].as_str()?.to_string(),
            owner_person_id: v["owner_person_id"].as_str()?.to_string(),
            created_by: v["created_by"].as_str().unwrap_or("").to_string(),
            label: v["label"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            expires_ms: v["expires_ms"].as_u64().unwrap_or(0),
            used_ms: v["used_ms"].as_u64(),
            node_id: v["node_id"].as_str().map(str::to_string),
        })
    }
}

/// Whether this person has a computer paired to Ergon (desktop_action works).
pub fn has_paired_node(root_data_dir: &Path, person_id: &str) -> bool {
    NodesStore::load(root_data_dir).nodes.iter().any(|n| n.owner_person_id == person_id)
}

/// After a restart, computers take a few seconds to connect again. Waits for this
/// person's, up to `patience`; returns at once when they have none.
pub fn wait_for_computer(root_data_dir: &Path, person_id: &str, patience: std::time::Duration) {
    let nodes = list_nodes_for(root_data_dir, person_id, false);
    let until = std::time::Instant::now() + patience;
    while !nodes.is_empty()
        && !nodes.iter().any(|n| crate::remote_tunnel::is_node_connected(&n.id))
        && std::time::Instant::now() < until
    {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// (id, name) of a computer paired to this person that is connected right now.
pub fn connected_computer_of(root_data_dir: &Path, person_id: &str) -> Option<(String, String)> {
    NodesStore::load(root_data_dir).nodes.into_iter().find(|n| n.owner_person_id == person_id && crate::remote_tunnel::is_node_connected(&n.id)).map(|n| (n.id, n.name))
}

#[derive(Default)]
struct NodesStore {
    nodes: Vec<DesktopNode>,
    pairing_tokens: Vec<PairingTokenRecord>,
}

impl NodesStore {
    fn load(root_data_dir: &Path) -> Self {
        let path = nodes_path(root_data_dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        let nodes = v["nodes"]
            .as_array()
            .map(|arr| arr.iter().filter_map(DesktopNode::from_json).collect())
            .unwrap_or_default();
        let pairing_tokens = v["pairing_tokens"]
            .as_array()
            .map(|arr| arr.iter().filter_map(PairingTokenRecord::from_json).collect())
            .unwrap_or_default();
        Self {
            nodes,
            pairing_tokens,
        }
    }

    fn save(&self, root_data_dir: &Path) -> Result<(), String> {
        let payload = json!({
            "nodes": self.nodes.iter().map(DesktopNode::to_storage_json).collect::<Vec<_>>(),
            "pairing_tokens": self.pairing_tokens.iter().map(PairingTokenRecord::to_json).collect::<Vec<_>>(),
        });
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| format!("serialize desktop_nodes: {e}"))?;
        atomic_write_bytes_with_mode(&nodes_path(root_data_dir), &bytes, Some(0o600))
            .map_err(|e| format!("save desktop_nodes: {e}"))
    }
}

#[derive(Clone, Debug)]
pub struct DesktopAuditEntry {
    pub seq: u64,
    pub ts_ms: u64,
    pub actor_person_id: String,
    pub actor_role: String,
    pub is_admin_remote: bool,
    pub node_id: String,
    pub node_owner_person_id: String,
    pub action: String,
    pub params_summary: String,
    pub ok: bool,
    pub before_snapshot_ref: Option<String>,
    pub after_snapshot_ref: Option<String>,
    pub ticket_id: Option<String>,
    pub prev_hash: String,
    pub hash: String,
}

impl DesktopAuditEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "seq": self.seq,
            "ts_ms": self.ts_ms,
            "actor_person_id": self.actor_person_id,
            "actor_role": self.actor_role,
            "is_admin_remote": self.is_admin_remote,
            "node_id": self.node_id,
            "node_owner_person_id": self.node_owner_person_id,
            "action": self.action,
            "params_summary": self.params_summary,
            "ok": self.ok,
            "before_snapshot_ref": self.before_snapshot_ref,
            "after_snapshot_ref": self.after_snapshot_ref,
            "ticket_id": self.ticket_id,
            "prev_hash": self.prev_hash,
            "hash": self.hash,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            seq: v["seq"].as_u64()?,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            actor_person_id: v["actor_person_id"].as_str().unwrap_or("").to_string(),
            actor_role: v["actor_role"].as_str().unwrap_or("").to_string(),
            is_admin_remote: v["is_admin_remote"].as_bool().unwrap_or(false),
            node_id: v["node_id"].as_str().unwrap_or("").to_string(),
            node_owner_person_id: v["node_owner_person_id"].as_str().unwrap_or("").to_string(),
            action: v["action"].as_str().unwrap_or("").to_string(),
            params_summary: v["params_summary"].as_str().unwrap_or("").to_string(),
            ok: v["ok"].as_bool().unwrap_or(false),
            before_snapshot_ref: v["before_snapshot_ref"].as_str().map(str::to_string),
            after_snapshot_ref: v["after_snapshot_ref"].as_str().map(str::to_string),
            ticket_id: v["ticket_id"].as_str().map(str::to_string),
            prev_hash: v["prev_hash"].as_str().unwrap_or("").to_string(),
            hash: v["hash"].as_str().unwrap_or("").to_string(),
        })
    }

    fn compute_hash(&self) -> String {
        let mut canonical = format!(
            "{}|{}|{}|{}|{}|{}|{}|{}|{}|{}|{}",
            self.seq,
            self.ts_ms,
            self.actor_person_id,
            self.actor_role,
            self.is_admin_remote,
            self.node_id,
            self.node_owner_person_id,
            self.action,
            self.params_summary,
            self.ok,
            self.prev_hash
        );
        if self.before_snapshot_ref.is_some()
            || self.after_snapshot_ref.is_some()
            || self.ticket_id.is_some()
        {
            canonical.push_str(&format!(
                "|{}|{}|{}",
                self.before_snapshot_ref.as_deref().unwrap_or(""),
                self.after_snapshot_ref.as_deref().unwrap_or(""),
                self.ticket_id.as_deref().unwrap_or("")
            ));
        }
        sha256_hex(canonical.as_bytes())
    }
}

#[derive(Clone, Debug)]
pub struct RemoteDesktopSession {
    pub session_id: String,
    pub actor_person_id: String,
    pub node_id: String,
    pub node_owner_person_id: String,
    pub started_ms: u64,
    pub last_action_ms: u64,
    pub last_action: String,
    pub action_count: u64,
    pub active: bool,
}

impl RemoteDesktopSession {
    pub fn to_json(&self) -> Value {
        json!({
            "session_id": self.session_id,
            "actor_person_id": self.actor_person_id,
            "node_id": self.node_id,
            "node_owner_person_id": self.node_owner_person_id,
            "started_ms": self.started_ms,
            "last_action_ms": self.last_action_ms,
            "last_action": self.last_action,
            "action_count": self.action_count,
            "active": self.active,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            session_id: v["session_id"].as_str()?.to_string(),
            actor_person_id: v["actor_person_id"].as_str().unwrap_or("").to_string(),
            node_id: v["node_id"].as_str().unwrap_or("").to_string(),
            node_owner_person_id: v["node_owner_person_id"].as_str().unwrap_or("").to_string(),
            started_ms: v["started_ms"].as_u64().unwrap_or(0),
            last_action_ms: v["last_action_ms"].as_u64().unwrap_or(0),
            last_action: v["last_action"].as_str().unwrap_or("").to_string(),
            action_count: v["action_count"].as_u64().unwrap_or(0),
            active: v["active"].as_bool().unwrap_or(true),
        })
    }
}

#[derive(Default)]
struct SessionsStore {
    sessions: Vec<RemoteDesktopSession>,
    audit: Vec<DesktopAuditEntry>,
}

impl SessionsStore {
    fn load(root_data_dir: &Path) -> Self {
        let path = sessions_path(root_data_dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        Self {
            sessions: v["sessions"]
                .as_array()
                .map(|arr| arr.iter().filter_map(RemoteDesktopSession::from_json).collect())
                .unwrap_or_default(),
            audit: v["audit"]
                .as_array()
                .map(|arr| arr.iter().filter_map(DesktopAuditEntry::from_json).collect())
                .unwrap_or_default(),
        }
    }

    fn save(&self, root_data_dir: &Path) -> Result<(), String> {
        let payload = json!({
            "sessions": self.sessions.iter().map(RemoteDesktopSession::to_json).collect::<Vec<_>>(),
            "audit": self.audit.iter().map(DesktopAuditEntry::to_json).collect::<Vec<_>>(),
        });
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| format!("serialize desktop_sessions: {e}"))?;
        atomic_write_bytes_with_mode(&sessions_path(root_data_dir), &bytes, Some(0o600))
            .map_err(|e| format!("save desktop_sessions: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn append_audit(
        &mut self,
        actor_person_id: &str,
        actor_role: &str,
        is_admin_remote: bool,
        node_id: &str,
        node_owner_person_id: &str,
        action: &str,
        params_summary: &str,
        ok: bool,
        before_snapshot_ref: Option<String>,
        after_snapshot_ref: Option<String>,
        ticket_id: Option<String>,
    ) -> u64 {
        let ts_ms = now_millis();
        let (seq, prev_hash) = match self.audit.last() {
            Some(last) => (last.seq + 1, last.hash.clone()),
            None => (1, "genesis".to_string()),
        };
        let mut entry = DesktopAuditEntry {
            seq,
            ts_ms,
            actor_person_id: actor_person_id.to_string(),
            actor_role: actor_role.to_string(),
            is_admin_remote,
            node_id: node_id.to_string(),
            node_owner_person_id: node_owner_person_id.to_string(),
            action: action.to_string(),
            params_summary: params_summary.to_string(),
            ok,
            before_snapshot_ref,
            after_snapshot_ref,
            ticket_id,
            prev_hash,
            hash: String::new(),
        };
        entry.hash = entry.compute_hash();
        // Unbounded append-only SHA-256 hash chain (never truncate genesis entries).
        self.audit.push(entry);

        if is_admin_remote {
            if let Some(sess) = self.sessions.iter_mut().find(|s| {
                s.active && s.actor_person_id == actor_person_id && s.node_id == node_id
            }) {
                sess.last_action_ms = ts_ms;
                sess.last_action = action.to_string();
                sess.action_count += 1;
            } else {
                let sseq = NEXT_SEQ.fetch_add(1, Ordering::SeqCst);
                self.sessions.push(RemoteDesktopSession {
                    session_id: format!("dsess-{ts_ms}-{sseq}"),
                    actor_person_id: actor_person_id.to_string(),
                    node_id: node_id.to_string(),
                    node_owner_person_id: node_owner_person_id.to_string(),
                    started_ms: ts_ms,
                    last_action_ms: ts_ms,
                    last_action: action.to_string(),
                    action_count: 1,
                    active: true,
                });
            }
        }
        seq
    }
}

pub fn verify_audit_chain(root_data_dir: &Path) -> (bool, usize) {
    lock_file!(nodes_path(root_data_dir));
    let store = SessionsStore::load(root_data_dir);
    for (i, entry) in store.audit.iter().enumerate() {
        if entry.hash != entry.compute_hash() {
            return (false, store.audit.len());
        }
        if i == 0 && entry.prev_hash != "genesis" {
            return (false, store.audit.len());
        }
        if i > 0 && entry.prev_hash != store.audit[i - 1].hash {
            return (false, store.audit.len());
        }
    }
    (true, store.audit.len())
}

#[allow(clippy::too_many_arguments)]
pub fn record_audit_entry(
    root_data_dir: &Path,
    actor_person_id: &str,
    actor_role: &str,
    is_admin_remote: bool,
    node_id: &str,
    node_owner_person_id: &str,
    action: &str,
    params_summary: &str,
    ok: bool,
    before_snapshot_ref: Option<String>,
    after_snapshot_ref: Option<String>,
    ticket_id: Option<String>,
) -> Result<u64, String> {
    lock_file!(nodes_path(root_data_dir));
    let mut store = SessionsStore::load(root_data_dir);
    let seq = store.append_audit(
        actor_person_id,
        actor_role,
        is_admin_remote,
        node_id,
        node_owner_person_id,
        action,
        params_summary,
        ok,
        before_snapshot_ref,
        after_snapshot_ref,
        ticket_id,
    );
    store.save(root_data_dir)?;
    Ok(seq)
}

pub fn is_caller_admin(root_data_dir: &Path, person_id: &str) -> bool {
    if auth::AuthStore::load(root_data_dir).has_users() {
        return auth::resolve_person_role(root_data_dir, person_id).is_admin();
    }
    let people_path = root_data_dir.join("people.json");
    if let Ok(text) = std::fs::read_to_string(&people_path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(arr) = v["people"].as_array() {
                if let Some(p) = arr.iter().find(|p| p["id"].as_str() == Some(person_id)) {
                    let r = p["role"].as_str().unwrap_or("");
                    return auth::Role::parse_strict(r) == Some(auth::Role::Admin);
                }
            }
        }
    }
    false
}

pub fn mint_pair_token(
    root_data_dir: &Path,
    owner_person_id: &str,
    created_by: &str,
    label: &str,
    expires_secs: Option<u64>,
) -> Result<Value, String> {
    let owner = owner_person_id.trim();
    if owner.is_empty() {
        return Err("owner_person_id is required".to_string());
    }
    let raw_hex = random_hex(32)?; // 256-bit CSPRNG
    let raw_token = format!("{TOKEN_PREFIX}{raw_hex}");
    let token_hash = sha256_hex(raw_token.as_bytes());
    let now = now_millis();
    let ttl_ms = expires_secs
        .unwrap_or(DEFAULT_TOKEN_TTL_SECS)
        .clamp(60, 7 * 86_400)
        * 1000;
    let seq = NEXT_SEQ.fetch_add(1, Ordering::SeqCst);
    let token_id = format!("dpt-{now}-{seq}");

    let rec = PairingTokenRecord {
        id: token_id.clone(),
        token_hash,
        owner_person_id: owner.to_string(),
        created_by: created_by.to_string(),
        label: truncate(label.trim(), 80),
        created_ms: now,
        expires_ms: now + ttl_ms,
        used_ms: None,
        node_id: None,
    };

    lock_file!(nodes_path(root_data_dir));
    let mut store = NodesStore::load(root_data_dir);
    // Prune stale used/expired tokens older than 30 days
    store
        .pairing_tokens
        .retain(|t| t.used_ms.is_none() || now.saturating_sub(t.created_ms) < 30 * 86_400_000);
    store.pairing_tokens.push(rec);
    store.save(root_data_dir)?;

    Ok(json!({
        "ok": true,
        "token": raw_token,
        "token_id": token_id,
        "owner_person_id": owner,
        "expires_ms": now + ttl_ms,
    }))
}

/// Checks whether a pairing token is well-formed, unused, and unexpired without consuming it.
pub fn is_active_pair_token(root_data_dir: &Path, raw_token: &str) -> bool {
    let raw = raw_token.trim();
    if !raw.starts_with(TOKEN_PREFIX) || raw.len() < TOKEN_PREFIX.len() + 32 {
        return false;
    }
    let presented_hash = sha256_hex(raw.as_bytes());
    let now = now_millis();
    lock_file!(nodes_path(root_data_dir));
    let store = NodesStore::load(root_data_dir);
    store.pairing_tokens.iter().any(|t| {
        t.used_ms.is_none()
            && t.expires_ms >= now
            && tripwire::ct_eq(t.token_hash.as_bytes(), presented_hash.as_bytes())
    })
}

pub fn pair_node_with_token(
    root_data_dir: &Path,
    raw_token: &str,
    name: &str,
    os: &str,
    arch: &str,
    driver: Option<&str>,
) -> Result<DesktopNode, DesktopActionErr> {
    pair_node_with_keys(root_data_dir, raw_token, name, os, arch, driver, None, None)
}

#[allow(clippy::too_many_arguments)]
pub fn pair_node_with_keys(
    root_data_dir: &Path,
    raw_token: &str,
    name: &str,
    os: &str,
    arch: &str,
    driver: Option<&str>,
    pubkey_hex: Option<&str>,
    x25519_pubkey_hex: Option<&str>,
) -> Result<DesktopNode, DesktopActionErr> {
    let raw = raw_token.trim();
    if !raw.starts_with(TOKEN_PREFIX) || raw.len() < TOKEN_PREFIX.len() + 32 {
        return Err(DesktopActionErr::Unauthorized(
            "invalid pairing token format".to_string(),
        ));
    }
    let presented_hash = sha256_hex(raw.as_bytes());
    let now = now_millis();

    lock_file!(nodes_path(root_data_dir));
    let mut store = NodesStore::load(root_data_dir);
    let tok_idx = store
        .pairing_tokens
        .iter()
        .position(|t| tripwire::ct_eq(t.token_hash.as_bytes(), presented_hash.as_bytes()))
        .ok_or_else(|| DesktopActionErr::Unauthorized("unknown pairing token".to_string()))?;

    if store.pairing_tokens[tok_idx].used_ms.is_some() {
        return Err(DesktopActionErr::Unauthorized(
            "pairing token has already been used".to_string(),
        ));
    }
    if store.pairing_tokens[tok_idx].expires_ms < now {
        return Err(DesktopActionErr::Unauthorized(
            "pairing token has expired".to_string(),
        ));
    }

    let owner = store.pairing_tokens[tok_idx].owner_person_id.clone();
    let label = store.pairing_tokens[tok_idx].label.clone();
    let clean_name = if name.trim().is_empty() {
        if label.is_empty() {
            format!("{owner}-desktop")
        } else {
            label
        }
    } else {
        truncate(name.trim(), 80)
    };
    let clean_os = if os.trim().is_empty() {
        std::env::consts::OS.to_string()
    } else {
        truncate(os.trim(), 32)
    };
    let clean_arch = if arch.trim().is_empty() {
        std::env::consts::ARCH.to_string()
    } else {
        truncate(arch.trim(), 32)
    };
    let clean_driver = driver
        .map(str::trim)
        .filter(|s| matches!(*s, "auto" | "sim" | "x11" | "wayland" | "windows"))
        .unwrap_or("auto")
        .to_string();

    let suffix = random_hex(6).map_err(DesktopActionErr::Internal)?;
    let node_id = format!("node-{suffix}");
    let node = DesktopNode {
        id: node_id.clone(),
        name: clean_name,
        owner_person_id: owner,
        os: clean_os,
        arch: clean_arch,
        status: "online".to_string(),
        driver: clean_driver,
        paired_ms: now,
        last_seen_ms: now,
        capabilities: default_capabilities(),
        pubkey_hex: pubkey_hex
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        x25519_pubkey_hex: x25519_pubkey_hex
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        remote_active: false,
        lease_holder: None,
        latency_ms: None,
        sim_state: SimDesktopState::default(),
    };
    store.pairing_tokens[tok_idx].used_ms = Some(now);
    store.pairing_tokens[tok_idx].node_id = Some(node_id);
    // Setting Ergon up again on a computer takes its old entry's place (in place: positions stay put).
    match store.nodes.iter().position(|n| n.owner_person_id == node.owner_person_id && n.name == node.name && !crate::remote_tunnel::is_node_connected(&n.id)) {
        Some(i) => store.nodes[i] = node.clone(),
        None => store.nodes.push(node.clone()),
    }
    store
        .save(root_data_dir)
        .map_err(DesktopActionErr::Internal)?;
    Ok(node)
}

pub fn register_node_direct(root_data_dir: &Path, node: DesktopNode) -> Result<DesktopNode, String> {
    lock_file!(nodes_path(root_data_dir));
    let mut store = NodesStore::load(root_data_dir);
    if let Some(existing) = store.nodes.iter_mut().find(|n| n.id == node.id) {
        *existing = node.clone();
    } else {
        store.nodes.push(node.clone());
    }
    store.save(root_data_dir)?;
    Ok(node)
}

pub fn set_node_remote_status(
    root_data_dir: &Path,
    node_id: &str,
    status: &str,
    remote_active: bool,
    lease_holder: Option<String>,
    latency_ms: Option<u64>,
) {
    lock_file!(nodes_path(root_data_dir));
    let mut store = NodesStore::load(root_data_dir);
    if let Some(node) = store.nodes.iter_mut().find(|n| n.id == node_id) {
        node.status = status.to_string();
        node.remote_active = remote_active;
        node.lease_holder = lease_holder;
        node.latency_ms = latency_ms;
        node.last_seen_ms = now_millis();
        let _ = store.save(root_data_dir);
    }
}

pub fn end_node_sessions(root_data_dir: &Path, node_id: &str) {
    lock_file!(nodes_path(root_data_dir));
    let mut sstore = SessionsStore::load(root_data_dir);
    for s in &mut sstore.sessions {
        if s.node_id == node_id && s.active {
            s.active = false;
            s.last_action_ms = now_millis();
        }
    }
    let _ = sstore.save(root_data_dir);
}

pub fn list_nodes_for(root_data_dir: &Path, person_id: &str, is_admin: bool) -> Vec<DesktopNode> {
    lock_file!(nodes_path(root_data_dir));
    let store = NodesStore::load(root_data_dir);
    store
        .nodes
        .into_iter()
        .filter(|n| is_admin || n.owner_person_id == person_id)
        .collect()
}

pub fn get_node(root_data_dir: &Path, node_id: &str) -> Option<DesktopNode> {
    lock_file!(nodes_path(root_data_dir));
    let store = NodesStore::load(root_data_dir);
    store.nodes.into_iter().find(|n| n.id == node_id)
}

pub fn get_sessions_and_audit(root_data_dir: &Path) -> Value {
    lock_file!(nodes_path(root_data_dir));
    let store = SessionsStore::load(root_data_dir);
    let mut chain_ok = true;
    for (i, entry) in store.audit.iter().enumerate() {
        if entry.hash != entry.compute_hash()
            || (i == 0 && entry.prev_hash != "genesis")
            || (i > 0 && entry.prev_hash != store.audit[i - 1].hash)
        {
            chain_ok = false;
            break;
        }
    }
    json!({
        "ok": true,
        "sessions": store.sessions.iter().map(RemoteDesktopSession::to_json).collect::<Vec<_>>(),
        "audit": store.audit.iter().rev().take(200).map(DesktopAuditEntry::to_json).collect::<Vec<_>>(),
        "audit_chain_verified": chain_ok,
        "audit_count": store.audit.len(),
    })
}

#[derive(Clone, Debug)]
pub enum DesktopActionErr {
    Unauthorized(String),
    Forbidden(String),
    NotFound(String),
    BadRequest(String),
    Internal(String),
}

impl DesktopActionErr {
    pub fn status_code(&self) -> u16 {
        match self {
            Self::Unauthorized(_) => 401,
            Self::Forbidden(_) => 403,
            Self::NotFound(_) => 404,
            Self::BadRequest(_) => 400,
            Self::Internal(_) => 500,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized(m)
            | Self::Forbidden(m)
            | Self::NotFound(m)
            | Self::BadRequest(m)
            | Self::Internal(m) => m,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DesktopActionOutput {
    pub node_id: String,
    pub owner_person_id: String,
    pub action: String,
    pub is_admin_remote: bool,
    pub audit_seq: u64,
    pub result: Value,
}

/// `ergonpair1.` + base64url(JSON {v, hub, token, key}), plus `net` {server, key} when the hub is
/// only reachable over the company network: setup joins it with that one-time key first.
pub fn pairing_code(hub_url: &str, token: &str, hub_pubkey_hex: &str, net: Option<(&str, &str)>) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut body = json!({"v": 1, "hub": hub_url.trim(), "token": token.trim(), "key": hub_pubkey_hex.trim()});
    if let Some((server, key)) = net {
        body["net"] = json!({"server": server, "key": key});
    }
    let body = body.to_string();
    let bytes = body.as_bytes();
    let mut out = String::with_capacity("ergonpair1.".len() + bytes.len() * 4 / 3 + 3);
    out.push_str("ergonpair1.");
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(n >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[n as usize & 63] as char);
        }
    }
    out
}

/// The longest a program the assistant starts on a paired computer may run.
const PC_WORK_TIMEOUT_MS: u64 = 30_000;

/// The latest picture of the app each person's assistant is working in, for Live View.
static LIVE: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());

pub fn live_frame(person_id: &str) -> Value {
    let live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    live.iter().find(|(p, _)| p == person_id).map_or(Value::Null, |(_, frame)| frame.clone())
}

/// Takes the picture out of a result: it is for the person's screen, not the model.
fn keep_frame(person_id: &str, result: &mut Value) {
    let Some(png) = result.as_object_mut().and_then(|o| o.remove("frame")).filter(Value::is_string) else { return };
    let mut live = LIVE.lock().unwrap_or_else(|p| p.into_inner());
    live.retain(|(p, _)| p != person_id);
    live.push((person_id.to_string(), json!({"image_base64": png, "ts_ms": now_millis()})));
}

/// The steps the assistant may take in apps, none of which touch the mouse, keyboard or focus.
pub const BACKGROUND_ACTIONS: [&str; 7] = ["windows", "open_app", "read_window", "click", "type_text", "press", "screenshot"];

fn background_params(args: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in ["window", "element", "text", "key", "append", "program", "args", "x", "y", "confirmed"] {
        if !args[key].is_null() {
            out.insert(key.to_string(), args[key].clone());
        }
    }
    Value::Object(out)
}

/// Programs running now on someone's own computer: (person, computer).
static PC_RUNNING: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

struct PcRunning(String, String);

impl PcRunning {
    fn start(person_id: &str, node_id: &str) -> Self {
        let entry = (person_id.to_string(), node_id.to_string());
        PC_RUNNING.lock().unwrap_or_else(|p| p.into_inner()).push(entry.clone());
        PcRunning(entry.0, entry.1)
    }
}

impl Drop for PcRunning {
    fn drop(&mut self) {
        let mut running = PC_RUNNING.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(i) = running.iter().position(|(p, n)| *p == self.0 && *n == self.1) {
            running.remove(i);
        }
    }
}

/// The person pressed Stop: end what their assistant is running on their computer.
pub fn stop_pc_work(root_data_dir: &Path, person_id: &str) {
    let nodes: Vec<String> = PC_RUNNING
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .filter(|(person, _)| person == person_id)
        .map(|(_, node)| node.clone())
        .collect();
    for node in nodes {
        let stopped = crate::remote_tunnel::rpc_call_from_control(
            &node,
            "exec.stop",
            json!({}),
            person_id,
            "employee",
            None,
            5_000,
        );
        record_audit_entry(
            root_data_dir,
            person_id,
            "employee",
            false,
            &node,
            person_id,
            "exec.stop",
            "stop pressed in the chat",
            stopped.is_ok(),
            None,
            None,
            None,
        )
        .ok();
    }
}

/// Rebuild the request for a program or file on a paired computer from the
/// few fields that are allowed.
pub fn pc_work_params(exec_action: &str, args: &Value) -> Result<Value, String> {
    let text = |key: &str| args[key].as_str().map(str::trim).filter(|s| !s.is_empty());
    let allowed = |path: &str| {
        if crate::desktop_driver::is_sensitive_fs_path(Path::new(path)) {
            Err("forbidden: passwords, keys and wallets stay closed".to_string())
        } else {
            Ok(())
        }
    };
    if exec_action == "exec.run" {
        let program = text("program").ok_or("run needs args.program")?;
        if !crate::cli_anything::is_safe_binary_name(program) {
            return Err(format!("blocked: '{program}' is not a program the assistant may start"));
        }
        let list = match &args["args"] {
            Value::Null => Vec::new(),
            Value::Array(items) => items
                .iter()
                .map(|v| v.as_str().map(str::to_string).ok_or("run args must be strings"))
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err("run needs args.args as a list of strings".to_string()),
        };
        for arg in &list {
            allowed(arg.split_once('=').map_or(arg.as_str(), |(_, value)| value))?;
        }
        return Ok(json!({
            "command": program,
            "args": list,
            "shell": false,
            "elevated": false,
            "as_person": true,
            "timeout_ms": PC_WORK_TIMEOUT_MS,
            "cwd": text("cwd"),
        }));
    }
    if exec_action == "fs.find" {
        return Ok(json!({"path": text("path"), "query": text("query"), "as_person": true}));
    }
    let path = text("path").ok_or("this needs args.path")?;
    allowed(path)?;
    if exec_action == "fs.read" {
        let path = if args["base64"] == true { crate::docs::split_sheet(path).0 } else { path };
        return Ok(json!({"path": path, "base64": args["base64"], "as_person": true}));
    }
    if args["content_base64"].is_string() {
        return Ok(json!({"path": path, "content_base64": args["content_base64"], "keep_previous": true, "as_person": true}));
    }
    let content = args["content"].as_str().ok_or("write_file needs args.content")?;
    Ok(json!({"path": path, "content": content, "keep_previous": true, "as_person": true}))
}

/// What the conversation must remember about a step in an app after the person's
/// answer, so the assistant neither does it twice nor tries it after a no.
pub fn app_step_note(decision: &Value, approve: bool, outcome: &str) -> Option<String> {
    decision["payload"]["action"].as_str()?.strip_prefix("ui.")?;
    let step = decision["summary"].as_str().unwrap_or("the step");
    match approve {
        false => Some(format!("You said NO to \"{step}\". I will not do that.")),
        true => (!outcome.starts_with("Approved, but")).then(|| format!("You said yes to \"{step}\", so I have just done that step. Do not do it again.")),
    }
}

/// The same control, key or spot as a step the person was asked about.
fn same_step(asked: &Value, method: &str, args: &Value) -> bool {
    if asked["action"] != method {
        return false;
    }
    if let (Some(x), Some(y), Some(ax), Some(ay)) = (args["x"].as_i64(), args["y"].as_i64(), asked["x"].as_i64(), asked["y"].as_i64()) {
        // By sight: near the same spot, or the same words on it.
        let words = |v: &Value| v["text"].as_str().unwrap_or("").trim().to_lowercase();
        return ((x - ax).abs() <= 40 && (y - ay).abs() <= 30) || (!words(args).is_empty() && words(args) == words(asked));
    }
    ["window", "element", "key", "text"].iter().all(|k| args[*k] == asked[*k])
}

/// A no stands for the rest of that conversation: the step is not run and not asked again.
/// `question` is what the computer would ask now, once it has said it needs a yes.
/// Element ids are renumbered on every read, so those steps are matched by the question only.
pub fn was_refused(decisions: &[Value], thread: &str, method: &str, args: &Value, question: Option<&str>) -> bool {
    // A no to clicking by sight in a window covers whatever would be clicked first.
    let about = |q: &str| q.split(", starting with").next().unwrap_or(q).to_string();
    !thread.is_empty() && decisions.iter().any(|d| {
        d["kind"] == "pc_work"
            && d["status"] == "denied"
            && d["thread_id"] == thread
            && ((d["payload"]["element"].is_null() && same_step(&d["payload"], method, args)) || question.is_some_and(|q| d["summary"].as_str().is_some_and(|s| about(s) == about(q))))
    })
}

/// A card of the assistant's own that asks again for what was refused in this conversation:
/// it names the refused button and its app, or talks of the no itself.
pub fn asks_again(decisions: &[Value], thread: &str, card: &str) -> bool {
    const FILLER: [&str; 12] = ["press", "in", "let", "your", "assistant", "click", "by", "sight", "starting", "with", "start", "the"];
    let words = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let said = words(card);
    let about_the_no = ["said no", "your no", "earlier no"].iter().any(|p| format!(" {} ", said.join(" ")).contains(&format!(" {p} ")));
    !thread.is_empty() && decisions.iter().any(|d| {
        if d["kind"] != "pc_work" || d["status"] != "denied" || d["thread_id"] != thread {
            return false;
        }
        let step = d["summary"].as_str().unwrap_or("");
        let button = words(step.split('"').nth(1).unwrap_or(""));
        let rest = words(step);
        let names_app = rest.iter().any(|w| w.len() > 2 && !FILLER.contains(&w.as_str()) && !button.contains(w) && said.contains(w));
        about_the_no || (!button.is_empty() && names_app && button.iter().all(|w| said.contains(w)))
    })
}

/// A step the person's yes has just run, which the assistant is now sending again.
/// Told once; a second send goes through, for someone who really wants it twice.
pub fn already_done(decisions: &[Value], thread: &str, method: &str, args: &Value) -> bool {
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let now = crate::records::now_millis();
    let found = decisions.iter().find(|d| {
        !thread.is_empty()
            && d["kind"] == "pc_work"
            && d["status"] == "approved"
            && d["thread_id"] == thread
            && d["resolved_ts"].as_u64().is_some_and(|t| now.saturating_sub(t.into()) < 600_000)
            && same_step(&d["payload"], method, args)
    });
    let Some(id) = found.and_then(|d| d["id"].as_str()) else { return false };
    let mut told = TOLD.lock().unwrap_or_else(|p| p.into_inner());
    if told.iter().any(|t| t == id) {
        return false;
    }
    told.push(id.to_string());
    true
}

/// Carry out, or drop, work on the person's computer that waited for them.
pub fn settle_pc_work(root_data_dir: &Path, person_id: &str, decision: &Value, approve: bool) -> String {
    if !approve {
        return "Declined — nothing was done on your computer.".to_string();
    }
    let payload = &decision["payload"];
    let background = payload["action"].as_str().is_some_and(|a| a.starts_with("ui."));
    match execute_desktop_action(
        root_data_dir,
        person_id,
        false,
        payload["node_id"].as_str(),
        payload["action"].as_str().unwrap_or(""),
        payload,
    ) {
        Ok(out) => {
            let said = |key: &str| truncate(out.result[key].as_str().unwrap_or("").trim(), 300);
            match payload["action"].as_str() {
                _ if background && out.result["needs_yes"].is_string() => {
                    "The app changed since you were asked, so nothing was pressed.".to_string()
                }
                Some("write_file" | "put_file") => {
                    format!("Saved {} on your computer.", payload["path"].as_str().unwrap_or("the file"))
                }
                Some("run") if out.result["ok"] == false => {
                    format!("It ran on your computer but did not finish well. {}", said("stderr")).trim().to_string()
                }
                _ => format!("Done on your computer. {}", said("stdout")).trim().to_string(),
            }
        }
        Err(e) => format!("Approved, but it failed: {}", e.message()),
    }
}

fn summarize_action_params(action: &str, args: &Value) -> String {
    if action.starts_with("ui.") {
        let text = |k: &str| args[k].as_str().unwrap_or("");
        return truncate(
            &format!("window={} element={} key={} program={} len={}", text("window"), text("element"), text("key"), text("program"), text("text").len()),
            160,
        );
    }
    match action {
        "exec.run" => truncate(
            &format!("{} {}", args["command"].as_str().unwrap_or(""), args["args"]),
            160,
        ),
        "fs.read" | "fs.write" => truncate(args["path"].as_str().unwrap_or(""), 160),
        "fs.find" => truncate(&format!("{} {}", args["path"].as_str().unwrap_or(""), args["query"].as_str().unwrap_or("")), 160),
        "click" | "double_click" => format!(
            "x={}, y={}, button={}",
            args["x"].as_i64().unwrap_or(0),
            args["y"].as_i64().unwrap_or(0),
            args["button"].as_str().unwrap_or("left")
        ),
        "focus_window" => format!(
            "window={}",
            truncate(
                args["window"]
                    .as_str()
                    .or_else(|| args["title"].as_str())
                    .unwrap_or(""),
                60
            )
        ),
        "type_text" => format!("len={}", args["text"].as_str().map(str::len).unwrap_or(0)),
        "hotkey" => format!(
            "keys={}",
            truncate(
                args["hotkey"]
                    .as_str()
                    .or_else(|| args["keys"].as_str())
                    .unwrap_or(""),
                40
            )
        ),
        "scroll" => format!(
            "delta_y={}",
            args["delta_y"]
                .as_i64()
                .or_else(|| args["amount"].as_i64())
                .unwrap_or(0)
        ),
        _ => String::new(),
    }
}

fn use_sim_driver(node: &DesktopNode) -> bool {
    if let Ok(drv) = std::env::var("ERGON_DESKTOP_DRIVER") {
        let d = drv.trim().to_ascii_lowercase();
        if d == "sim" {
            return true;
        }
    }
    node.driver == "sim"
}

fn run_sim_action(node: &mut DesktopNode, action: &str, args: &Value) -> Result<Value, DesktopActionErr> {
    node.sim_state.action_count += 1;
    match action {
        "status" => Ok(json!({
            "driver": "sim",
            "status": node.status,
            "node_id": node.id,
            "name": node.name,
            "os": node.os,
            "active_window": node.sim_state.windows.iter().find(|w| w.focused).map(|w| w.title.clone()),
            "cursor": { "x": node.sim_state.cursor_x, "y": node.sim_state.cursor_y },
            "action_count": node.sim_state.action_count,
        })),
        "list_windows" => Ok(json!({
            "driver": "sim",
            "windows": node.sim_state.windows.iter().map(SimWindow::to_json).collect::<Vec<_>>(),
        })),
        "focus_window" => {
            let target = args["window"]
                .as_str()
                .or_else(|| args["title"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| DesktopActionErr::BadRequest("focus_window needs window or title".to_string()))?;
            let t_low = target.to_ascii_lowercase();
            let mut matched = None;
            for w in &mut node.sim_state.windows {
                let is_match = w.id.eq_ignore_ascii_case(target)
                    || w.title.to_ascii_lowercase().contains(&t_low)
                    || w.app.to_ascii_lowercase().contains(&t_low);
                w.focused = is_match && matched.is_none();
                if w.focused {
                    matched = Some(w.clone());
                }
            }
            if let Some(w) = matched {
                Ok(json!({
                    "driver": "sim",
                    "focused_window": w.to_json(),
                }))
            } else {
                // Restore focus to first window if none matched
                if let Some(first) = node.sim_state.windows.first_mut() {
                    first.focused = true;
                }
                Err(DesktopActionErr::NotFound(format!(
                    "window matching '{target}' not found"
                )))
            }
        }
        "click" | "double_click" => {
            let x = args["x"].as_i64().unwrap_or(node.sim_state.cursor_x);
            let y = args["y"].as_i64().unwrap_or(node.sim_state.cursor_y);
            let button = args["button"].as_str().unwrap_or("left");
            node.sim_state.cursor_x = x;
            node.sim_state.cursor_y = y;
            Ok(json!({
                "driver": "sim",
                "action": action,
                "x": x,
                "y": y,
                "button": button,
            }))
        }
        "type_text" => {
            let text = args["text"]
                .as_str()
                .ok_or_else(|| DesktopActionErr::BadRequest("type_text needs args.text".to_string()))?;
            node.sim_state.last_typed = truncate(text, 500);
            Ok(json!({
                "driver": "sim",
                "typed_chars": text.chars().count(),
                "active_window": node.sim_state.windows.iter().find(|w| w.focused).map(|w| w.title.clone()),
            }))
        }
        "hotkey" => {
            let keys = args["hotkey"]
                .as_str()
                .or_else(|| args["keys"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| DesktopActionErr::BadRequest("hotkey needs args.hotkey or args.keys".to_string()))?;
            node.sim_state.last_hotkey = truncate(keys, 64);
            Ok(json!({
                "driver": "sim",
                "hotkey": node.sim_state.last_hotkey,
            }))
        }
        "scroll" => {
            let delta = args["delta_y"]
                .as_i64()
                .or_else(|| args["amount"].as_i64())
                .unwrap_or_else(|| match args["direction"].as_str() {
                    Some("up") => -3,
                    _ => 3,
                });
            node.sim_state.scroll_y += delta;
            Ok(json!({
                "driver": "sim",
                "delta_y": delta,
                "scroll_y": node.sim_state.scroll_y,
            }))
        }
        "screenshot" => {
            let b64 = encode_base64(SIM_PNG_BYTES);
            Ok(json!({
                "driver": "sim",
                "mime_type": "image/png",
                "width": 1280,
                "height": 800,
                "image_base64": b64,
                "active_window": node.sim_state.windows.iter().find(|w| w.focused).map(|w| w.title.clone()),
                "windows": node.sim_state.windows.iter().map(SimWindow::to_json).collect::<Vec<_>>(),
            }))
        }
        other => Err(DesktopActionErr::BadRequest(format!(
            "unsupported desktop_action '{other}'"
        ))),
    }
}

fn run_native_desktop_action(
    node: &DesktopNode,
    action: &str,
    args: &Value,
) -> Result<Value, DesktopActionErr> {
    let drv_hint = Some(node.driver.as_str());
    desktop_driver::execute_native_or_sim(drv_hint, action, args, None)
        .map_err(DesktopActionErr::Internal)
}

pub fn execute_desktop_action(
    root_data_dir: &Path,
    caller_person_id: &str,
    caller_is_admin: bool,
    node_id_opt: Option<&str>,
    action: &str,
    args: &Value,
) -> Result<DesktopActionOutput, DesktopActionErr> {
    let clean_action = action.trim().to_ascii_lowercase();
    let background = clean_action.strip_prefix("ui.").is_some_and(|a| BACKGROUND_ACTIONS.contains(&a));
    if !background && !matches!(
        clean_action.as_str(),
        "screenshot"
            | "screen.capture"
            | "list_windows"
            | "a11y_tree"
            | "a11y.tree"
            | "focus_window"
            | "click"
            | "double_click"
            | "type_text"
            | "hotkey"
            | "scroll"
            | "status"
            | "view_screen"
            | "run"
            | "read_file"
            | "write_file"
            | "find_files"
            | "put_file"
    ) {
        return Err(DesktopActionErr::BadRequest(format!(
            "unsupported desktop_action '{clean_action}'"
        )));
    }
    let exec_action = match clean_action.as_str() {
        "view_screen" | "screen.capture" => "screenshot",
        "a11y.tree" => "a11y_tree",
        "run" => "exec.run",
        "read_file" => "fs.read",
        "write_file" | "put_file" => "fs.write",
        "find_files" => "fs.find",
        other => other,
    };
    // Programs and files: only these exact fields reach the computer, so a
    // caller can never ask for a shell or for raised rights.
    let pc_work = matches!(exec_action, "exec.run" | "fs.read" | "fs.write" | "fs.find");
    let pc_params = pc_work
        .then(|| pc_work_params(exec_action, args))
        .transpose()
        .map_err(DesktopActionErr::BadRequest)?
        .or_else(|| background.then(|| background_params(args)));
    let args = pc_params.as_ref().unwrap_or(args);

    let (idx, node_id, owner, driver, is_admin_remote, use_remote_tunnel) = {
        lock_file!(nodes_path(root_data_dir));
        let nodes_store = NodesStore::load(root_data_dir);
        let mut sessions_store = SessionsStore::load(root_data_dir);

        let idx = if let Some(nid) = node_id_opt.map(str::trim).filter(|s| !s.is_empty()) {
            nodes_store
                .nodes
                .iter()
                .position(|n| n.id == nid)
                .ok_or_else(|| {
                    DesktopActionErr::NotFound(format!("desktop node '{nid}' not found"))
                })?
        } else {
            // Of several, the one answering now; failing that, the latest set up.
            let mine = || nodes_store.nodes.iter().enumerate().filter(|(_, n)| n.owner_person_id == caller_person_id);
            mine()
                .find(|(_, n)| crate::remote_tunnel::is_node_connected(&n.id))
                .or_else(|| mine().max_by_key(|(_, n)| n.paired_ms))
                .map(|(i, _)| i)
                .ok_or_else(|| {
                    DesktopActionErr::NotFound(
                        "no paired desktop workstation found for this employee".to_string(),
                    )
                })?
        };

        let node_id = nodes_store.nodes[idx].id.clone();
        let owner = nodes_store.nodes[idx].owner_person_id.clone();
        let actor_role = if caller_is_admin { "admin" } else { "employee" };

        // STRICT ISOLATION: non-admin employees can ONLY control their own paired nodes.
        if owner != caller_person_id && !caller_is_admin {
            sessions_store.append_audit(
                caller_person_id,
                actor_role,
                false,
                &node_id,
                &owner,
                &format!("denied:{clean_action}"),
                &summarize_action_params(exec_action, args),
                false,
                None,
                None,
                None,
            );
            let _ = sessions_store.save(root_data_dir);
            return Err(DesktopActionErr::Forbidden(format!(
                "403 forbidden: employee '{caller_person_id}' cannot access desktop node '{node_id}' owned by '{owner}'"
            )));
        }

        // Nobody's agent runs programs or opens files on someone else's
        // computer, administrators included.
        if (pc_work || background) && owner != caller_person_id {
            return Err(DesktopActionErr::Forbidden(
                "403 forbidden: programs and files are only for your own computer".to_string(),
            ));
        }

        let is_admin_remote = caller_is_admin && owner != caller_person_id;
        let connected = crate::remote_tunnel::is_node_connected(&node_id);
        if pc_work && !connected {
            return Err(DesktopActionErr::NotFound(
                "that computer is not connected right now".to_string(),
            ));
        }
        (
            idx,
            node_id,
            owner,
            nodes_store.nodes[idx].driver.clone(),
            is_admin_remote,
            connected,
        )
    };

    let actor_role = if caller_is_admin { "admin" } else { "employee" };
    if use_remote_tunnel {
        let rpc_method = match exec_action {
            "screenshot" => "screen.capture",
            "a11y_tree" | "list_windows" => "a11y.tree",
            "status" => "session.status",
            other => other,
        };
        let running = (pc_work && rpc_method == "exec.run")
            .then(|| PcRunning::start(caller_person_id, &node_id));
        let rpc_res = crate::remote_tunnel::rpc_call_from_control(
            &node_id,
            rpc_method,
            args.clone(),
            caller_person_id,
            actor_role,
            None,
            if pc_work || background { PC_WORK_TIMEOUT_MS + 5_000 } else { 10_000 },
        );
        drop(running);
        lock_file!(nodes_path(root_data_dir));
        let mut nodes_store = NodesStore::load(root_data_dir);
        let mut sessions_store = SessionsStore::load(root_data_dir);
        return match rpc_res {
            Ok(mut result) => {
                keep_frame(caller_person_id, &mut result);
                if let Some(n) = nodes_store.nodes.iter_mut().find(|n| n.id == node_id) {
                    n.last_seen_ms = now_millis();
                    n.status = "online".to_string();
                }
                let _ = nodes_store.save(root_data_dir);
                let audit_seq = sessions_store.append_audit(
                    caller_person_id,
                    actor_role,
                    is_admin_remote,
                    &node_id,
                    &owner,
                    &clean_action,
                    &summarize_action_params(exec_action, args),
                    true,
                    None,
                    None,
                    None,
                );
                let _ = sessions_store.save(root_data_dir);
                Ok(DesktopActionOutput {
                    node_id,
                    owner_person_id: owner,
                    action: clean_action,
                    is_admin_remote,
                    audit_seq,
                    result,
                })
            }
            Err(e) => {
                sessions_store.append_audit(
                    caller_person_id,
                    actor_role,
                    is_admin_remote,
                    &node_id,
                    &owner,
                    &clean_action,
                    &summarize_action_params(exec_action, args),
                    false,
                    None,
                    None,
                    None,
                );
                let _ = sessions_store.save(root_data_dir);
                Err(DesktopActionErr::Internal(e))
            }
        };
    }

    lock_file!(nodes_path(root_data_dir));
    let mut nodes_store = NodesStore::load(root_data_dir);
    let mut sessions_store = SessionsStore::load(root_data_dir);
    let _ = driver;
    let sim = use_sim_driver(&nodes_store.nodes[idx]);
    // Without its tunnel, a paired computer is simply offline. Only on one person's own
    // computer can "this machine" be the computer meant.
    let res = if !sim && crate::auth::is_shared_server(root_data_dir) {
        Err(DesktopActionErr::NotFound(
            "that computer is not connected right now".to_string(),
        ))
    } else if sim {
        if let Some(method) = exec_action.strip_prefix("ui.") {
            desktop_driver::sim::background(method, args).map_err(DesktopActionErr::BadRequest)
        } else if exec_action == "a11y_tree" {
            let mut vd = desktop_driver::sim::VirtualDesktop {
                cursor_x: nodes_store.nodes[idx].sim_state.cursor_x,
                cursor_y: nodes_store.nodes[idx].sim_state.cursor_y,
                scroll_y: nodes_store.nodes[idx].sim_state.scroll_y,
                last_typed: nodes_store.nodes[idx].sim_state.last_typed.clone(),
                last_hotkey: nodes_store.nodes[idx].sim_state.last_hotkey.clone(),
                action_count: nodes_store.nodes[idx].sim_state.action_count,
                ..Default::default()
            };
            desktop_driver::sim::execute_action(&mut vd, "a11y_tree", args)
                .map_err(DesktopActionErr::Internal)
        } else {
            run_sim_action(&mut nodes_store.nodes[idx], exec_action, args)
        }
    } else {
        run_native_desktop_action(&nodes_store.nodes[idx], exec_action, args)
    };

    match res {
        Ok(mut result) => {
            keep_frame(caller_person_id, &mut result);
            nodes_store.nodes[idx].last_seen_ms = now_millis();
            nodes_store.nodes[idx].status = "online".to_string();
            nodes_store
                .save(root_data_dir)
                .map_err(DesktopActionErr::Internal)?;
            let audit_seq = sessions_store.append_audit(
                caller_person_id,
                actor_role,
                is_admin_remote,
                &node_id,
                &owner,
                &clean_action,
                &summarize_action_params(exec_action, args),
                true,
                None,
                None,
                None,
            );
            sessions_store
                .save(root_data_dir)
                .map_err(DesktopActionErr::Internal)?;
            Ok(DesktopActionOutput {
                node_id,
                owner_person_id: owner,
                action: clean_action,
                is_admin_remote,
                audit_seq,
                result,
            })
        }
        Err(e) => {
            sessions_store.append_audit(
                caller_person_id,
                actor_role,
                is_admin_remote,
                &node_id,
                &owner,
                &clean_action,
                &summarize_action_params(exec_action, args),
                false,
                None,
                None,
                None,
            );
            let _ = sessions_store.save(root_data_dir);
            Err(e)
        }
    }
}

#[cfg(test)]
mod answer_tests {
    use super::*;

    fn answered(status: &str, payload: Value) -> Vec<Value> {
        vec![json!({"id": format!("d-{status}"), "kind": "pc_work", "status": status, "thread_id": "t", "summary": "Press \"Send report\" in Counter?", "resolved_ts": crate::records::now_millis() as u64, "payload": payload})]
    }

    #[test]
    fn a_no_covers_the_spot_and_the_words_in_that_conversation_only() {
        let no = answered("denied", json!({"action": "ui.click", "window": "Counter", "x": 320, "y": 148, "text": "Send report"}));
        let tries = |x: i64, y: i64, text: &str| json!({"window": "590354", "x": x, "y": y, "text": text});
        assert!(was_refused(&no, "t", "ui.click", &tries(335, 150, "Next"), None), "same spot, other words");
        assert!(was_refused(&no, "t", "ui.click", &tries(40, 40, "send report "), None), "same words, other spot");
        assert!(!was_refused(&no, "t", "ui.click", &tries(120, 148, "Count"), None));
        assert!(!was_refused(&no, "other", "ui.click", &tries(320, 148, "Send report"), None));
        assert!(was_refused(&no, "t", "ui.click", &json!({"element": "e9"}), Some("Press \"Send report\" in Counter?")));
    }

    #[test]
    fn a_no_to_one_control_does_not_block_whatever_gets_its_id_next() {
        let no = answered("denied", json!({"action": "ui.click", "window": "1", "element": "e2"}));
        let next = json!({"window": "1", "element": "e2"});
        assert!(!was_refused(&no, "t", "ui.click", &next, None));
        assert!(!was_refused(&no, "t", "ui.click", &next, Some("Press \"Delete\" in Counter?")));
    }

    #[test]
    fn a_card_that_asks_again_is_known_by_the_button_or_by_the_no() {
        let no = answered("denied", json!({"action": "ui.click"}));
        assert!(asks_again(&no, "t", "Shall I send the report in Counter now?"));
        assert!(asks_again(&no, "t", "Your no still stands. Change it?"));
        assert!(!asks_again(&no, "t", "Who should I send the report to?"), "another question may use the same words");
        assert!(!asks_again(&no, "t", "Should I reverse the order of the rows?"));
        assert!(!asks_again(&no, "t", "Which box number should I use?"));
        assert!(!asks_again(&no, "other", "Shall I send the report?"));
    }

    #[test]
    fn a_step_the_yes_already_ran_is_held_back_once() {
        let yes = answered("approved", json!({"action": "ui.click", "x": 120, "y": 148, "text": "Count"}));
        let again = json!({"x": 124, "y": 150, "text": "Count"});
        assert!(already_done(&yes, "t", "ui.click", &again));
        assert!(!already_done(&yes, "t", "ui.click", &again));
    }
}
