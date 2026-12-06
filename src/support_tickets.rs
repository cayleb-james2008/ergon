//! Employee & Agent Support Tickets -> Management Hub + Specialized Support Agent.
//!
//! Persisted atomically (`0600`) at `<root_data_dir>/company/support_tickets.json`
//! with `idempotency_keys` written BEFORE any upstream hub relay so retries never
//! produce duplicate tickets.

use crate::contracts::scrub_user_text;
use crate::desktop_control;
use crate::desktop_driver;
use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::remote_tunnel;
use crate::sse::RunEventBus;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::tripwire::{self, ct_eq, hmac_sha256};
use crate::{Config, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

static TICKET_LOCK: Mutex<()> = Mutex::new(());
static NEXT_TKT_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn tickets_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("support_tickets.json")
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Scrub secrets, bearer tokens, API keys, and env key/value pairs from diagnostic text.
pub fn sanitize_diagnostics_text(raw: &str) -> String {
    let mut text = tripwire::redact(raw);
    // Scrub inline KEY=VALUE patterns for sensitive env names
    let sensitive_keys = [
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "CREDENTIAL",
        "AUTH",
        "ERGON_SUPPORT_HUB_SECRET",
        "ERGON_GATE_TOKEN",
        "ERGON_ADMIN_TOKEN",
        "ERGON_MODEL_API_KEY",
        "OPENAI_API_KEY",
        "ANTHROPIC_API_KEY",
    ];
    let mut cleaned_lines = Vec::new();
    for line in text.lines() {
        let mut out_line = line.to_string();
        for tok in line.split_whitespace() {
            if let Some((k, v)) = tok.split_once('=') {
                let k_up = k.to_ascii_uppercase();
                if sensitive_keys.iter().any(|s| k_up.contains(s)) && !v.is_empty() {
                    out_line = out_line.replace(tok, &format!("{k}=[REDACTED]"));
                }
            }
            let t_clean = tok.trim_matches(|c: char| matches!(c, '"' | '\'' | ',' | ';' | ')'));
            if (t_clean.starts_with("ergk_")
                || t_clean.starts_with("ergd_")
                || t_clean.starts_with("sk-")
                || t_clean.starts_with("ghp_")
                || t_clean.starts_with("AKIA")
                || t_clean.starts_with("AIza"))
                && t_clean.len() > 10
            {
                out_line = out_line.replace(t_clean, "[REDACTED]");
            }
        }
        cleaned_lines.push(out_line);
    }
    text = cleaned_lines.join("\n");
    truncate(&crate::redact_host_paths(&text), 1200)
}

#[derive(Clone, Debug)]
pub struct TicketComment {
    pub id: String,
    pub ts_ms: u64,
    pub author_person_id: String,
    pub author_name: String,
    pub author_role: String,
    pub body: String,
}

impl TicketComment {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "ts_ms": self.ts_ms,
            "author_person_id": self.author_person_id,
            "author_name": self.author_name,
            "author_role": self.author_role,
            "body": self.body,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            author_person_id: v["author_person_id"].as_str().unwrap_or("").to_string(),
            author_name: v["author_name"].as_str().unwrap_or("").to_string(),
            author_role: v["author_role"].as_str().unwrap_or("employee").to_string(),
            body: v["body"].as_str().unwrap_or("").to_string(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct SupportTicket {
    pub id: String,
    pub idempotency_key: String,
    pub person_id: String,
    pub person_name: String,
    pub filed_by: String, // "employee" | "agent"
    pub thread_id: Option<String>,
    pub node_id: Option<String>,
    pub remote_active: bool,
    pub title: String,
    pub description: String,
    pub category: String,
    pub severity: String,
    pub status: String, // open | triaging | in_progress | verifying | resolved | escalated_human
    pub diagnostics: Value,
    pub screenshot_ref: Option<String>,
    pub diagnostic_bundle_ref: Option<String>,
    pub swarm_id: Option<String>,
    pub comments: Vec<TicketComment>,
    pub resolution: Option<String>,
    pub resolved_by: Option<String>,
    pub resolved_ms: Option<u64>,
    pub support_agent_steps: Vec<Value>,
    pub relayed_to_hub: bool,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl SupportTicket {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "idempotency_key": self.idempotency_key,
            "person_id": self.person_id,
            "person_name": self.person_name,
            "filed_by": self.filed_by,
            "thread_id": self.thread_id,
            "node_id": self.node_id,
            "remote_active": self.remote_active,
            "title": self.title,
            "description": self.description,
            "category": self.category,
            "severity": self.severity,
            "status": self.status,
            "diagnostics": self.diagnostics,
            "screenshot_ref": self.screenshot_ref,
            "diagnostic_bundle_ref": self.diagnostic_bundle_ref,
            "swarm_id": self.swarm_id,
            "comments": self.comments.iter().map(TicketComment::to_json).collect::<Vec<_>>(),
            "resolution": self.resolution,
            "resolved_by": self.resolved_by,
            "resolved_ms": self.resolved_ms,
            "support_agent_steps": self.support_agent_steps,
            "relayed_to_hub": self.relayed_to_hub,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        if id.is_empty() {
            return None;
        }
        let idempotency_key = v["idempotency_key"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&id)
            .to_string();
        let comments = v["comments"]
            .as_array()
            .map(|arr| arr.iter().filter_map(TicketComment::from_json).collect())
            .unwrap_or_default();
        let steps = v["support_agent_steps"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let filed_by = match v["filed_by"].as_str().unwrap_or("employee") {
            "agent" => "agent".to_string(),
            _ => "employee".to_string(),
        };
        let node_id = v["node_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                v["diagnostics"]["paired_node_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        Some(Self {
            id,
            idempotency_key,
            person_id: v["person_id"].as_str().unwrap_or("").to_string(),
            person_name: v["person_name"].as_str().unwrap_or("").to_string(),
            filed_by,
            thread_id: v["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            node_id,
            remote_active: v["remote_active"].as_bool().unwrap_or(false),
            title: v["title"].as_str().unwrap_or("Support Request").to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            category: v["category"].as_str().unwrap_or("other").to_string(),
            severity: v["severity"].as_str().unwrap_or("normal").to_string(),
            status: v["status"].as_str().unwrap_or("open").to_string(),
            diagnostics: if v["diagnostics"].is_object() {
                v["diagnostics"].clone()
            } else {
                json!({})
            },
            screenshot_ref: v["screenshot_ref"].as_str().map(str::to_string),
            diagnostic_bundle_ref: v["diagnostic_bundle_ref"].as_str().map(str::to_string),
            swarm_id: v["swarm_id"].as_str().map(str::to_string),
            comments,
            resolution: v["resolution"].as_str().map(str::to_string),
            resolved_by: v["resolved_by"].as_str().map(str::to_string),
            resolved_ms: v["resolved_ms"].as_u64(),
            support_agent_steps: steps,
            relayed_to_hub: v["relayed_to_hub"].as_bool().unwrap_or(false),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

pub fn publish_ticket_updated(events: Option<&RunEventBus>, t: &SupportTicket) {
    let Some(bus) = events else { return };
    let mut payload = json!({
        "ticket_id": t.id,
        "status": t.status,
        "filed_by": t.filed_by,
        "person_id": t.person_id,
        "remote_active": t.remote_active,
    });
    if let Some(ref res) = t.resolution {
        payload["resolution"] = json!(scrub_user_text(res));
    }
    bus.publish(
        "ticket_updated",
        &t.person_id,
        "",
        t.thread_id.as_deref().unwrap_or("main"),
        payload,
    );
}

#[derive(Default)]
struct TicketsStore {
    tickets: Vec<SupportTicket>,
    /// Pre-side-effect idempotency table (`key` -> `ticket_id`).
    idempotency_keys: HashMap<String, String>,
}

impl TicketsStore {
    fn load(root_data_dir: &Path) -> Self {
        let path = tickets_path(root_data_dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        let tickets = v["tickets"]
            .as_array()
            .map(|arr| arr.iter().filter_map(SupportTicket::from_json).collect())
            .unwrap_or_default();
        let mut idempotency_keys = HashMap::new();
        if let Some(obj) = v["idempotency_keys"].as_object() {
            for (k, val) in obj {
                if let Some(tid) = val.as_str() {
                    idempotency_keys.insert(k.clone(), tid.to_string());
                }
            }
        }
        Self {
            tickets,
            idempotency_keys,
        }
    }

    fn save(&self, root_data_dir: &Path) -> Result<(), String> {
        let idem_val: Value = Value::Object(
            self.idempotency_keys
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect(),
        );
        let payload = json!({
            "tickets": self.tickets.iter().map(SupportTicket::to_json).collect::<Vec<_>>(),
            "idempotency_keys": idem_val,
        });
        let bytes = serde_json::to_vec_pretty(&payload)
            .map_err(|e| format!("serialize support_tickets: {e}"))?;
        atomic_write_bytes_with_mode(&tickets_path(root_data_dir), &bytes, Some(0o600))
            .map_err(|e| format!("save support_tickets: {e}"))
    }
}

pub fn build_sanitized_diagnostics(
    root_data_dir: &Path,
    person_id: &str,
    recent_failure: Option<&str>,
) -> Value {
    let nodes = desktop_control::list_nodes_for(root_data_dir, person_id, false);
    let paired_node_id = nodes.first().map(|n| n.id.clone());
    let summary = recent_failure
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(sanitize_diagnostics_text)
        .unwrap_or_default();
    json!({
        "app_version": env!("CARGO_PKG_VERSION"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "paired_node_id": paired_node_id,
        "recent_failure_summary": summary,
    })
}

fn sanitize_diagnostics_value(raw: &Value) -> Value {
    if !raw.is_object() {
        return json!({});
    }
    let mut out = serde_json::Map::new();
    for (k, v) in raw.as_object().unwrap() {
        let k_up = k.to_ascii_uppercase();
        if k_up.contains("SECRET")
            || k_up.contains("TOKEN")
            || k_up.contains("PASSWORD")
            || k_up.contains("API_KEY")
            || k_up.contains("CREDENTIAL")
            || k_up == "ENV"
        {
            continue;
        }
        let clean_v = match v {
            Value::String(s) => Value::String(sanitize_diagnostics_text(s)),
            other => other.clone(),
        };
        out.insert(k.clone(), clean_v);
    }
    Value::Object(out)
}

pub fn sign_hub_payload_with_meta(
    secret: &str,
    ts_secs: u64,
    nonce: &str,
    body_bytes: &[u8],
) -> String {
    let mut msg = format!("{ts_secs}.{nonce}.").into_bytes();
    msg.extend_from_slice(body_bytes);
    let mac = hmac_sha256(secret.as_bytes(), &msg);
    format!("sha256={}", hex_lower(&mac))
}

pub fn verify_hub_signature_with_timestamp(
    secret: &str,
    signature_header: &str,
    timestamp_header: Option<&str>,
    nonce_header: Option<&str>,
    body_bytes: &[u8],
) -> bool {
    let Some(ts_raw) = timestamp_header.map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let Ok(ts_secs) = ts_raw.parse::<u64>() else {
        return false;
    };
    let now_secs = now_millis() / 1000;
    if ts_secs.abs_diff(now_secs) > 300 {
        return false;
    }
    let nonce = nonce_header.map(str::trim).unwrap_or("");
    if nonce.len() < 8 {
        return false;
    }

    let presented = signature_header.trim();
    let presented_hex = presented
        .strip_prefix("sha256=")
        .or_else(|| presented.strip_prefix("SHA256="))
        .unwrap_or(presented)
        .trim()
        .to_ascii_lowercase();
    if presented_hex.len() != 64 {
        return false;
    }
    let mut msg = format!("{ts_secs}.{nonce}.").into_bytes();
    msg.extend_from_slice(body_bytes);
    let expected = hex_lower(&hmac_sha256(secret.as_bytes(), &msg));
    ct_eq(presented_hex.as_bytes(), expected.as_bytes())
}

pub fn verify_hub_signature_with_replay(
    secret: &str,
    signature_header: &str,
    timestamp_header: Option<&str>,
    nonce_header: Option<&str>,
    body_bytes: &[u8],
) -> bool {
    if !verify_hub_signature_with_timestamp(
        secret,
        signature_header,
        timestamp_header,
        nonce_header,
        body_bytes,
    ) {
        return false;
    }
    let ts_secs = timestamp_header
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let now_secs = now_millis() / 1000;
    let nonce = nonce_header.map(str::trim).unwrap_or("");
    static SEEN_NONCES: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
    let mut guard = SEEN_NONCES.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    map.retain(|_, seen_ts| seen_ts.abs_diff(now_secs) <= 300);
    if map.contains_key(nonce) {
        return false;
    }
    map.insert(nonce.to_string(), ts_secs);
    true
}

pub fn sign_hub_payload(secret: &str, body_bytes: &[u8]) -> String {
    let mac = hmac_sha256(secret.as_bytes(), body_bytes);
    format!("sha256={}", hex_lower(&mac))
}

pub fn verify_hub_signature(secret: &str, signature_header: &str, body_bytes: &[u8]) -> bool {
    let presented = signature_header.trim();
    let presented_hex = presented
        .strip_prefix("sha256=")
        .or_else(|| presented.strip_prefix("SHA256="))
        .unwrap_or(presented)
        .trim()
        .to_ascii_lowercase();
    if presented_hex.len() != 64 {
        return false;
    }
    let expected = hex_lower(&hmac_sha256(secret.as_bytes(), body_bytes));
    ct_eq(presented_hex.as_bytes(), expected.as_bytes())
}

fn resolve_hub_ingest_url(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.ends_with("/api/management/tickets/ingest") {
        trimmed.to_string()
    } else if let Some(after_scheme) = trimmed.split("://").nth(1) {
        if after_scheme.contains('/') {
            trimmed.to_string()
        } else {
            format!("{trimmed}/api/management/tickets/ingest")
        }
    } else {
        trimmed.to_string()
    }
}

fn relay_ticket_to_hub(ticket: &SupportTicket) -> Result<(), String> {
    post_to_hub(&json!({
        "idempotency_key": ticket.idempotency_key,
        "ticket": ticket.to_json(),
    }))
    .map(|_| ())
}

/// Posts to the Ergon team's hub, signed. `Ok(false)` when no hub is set up.
pub fn post_to_hub(body_val: &serde_json::Value) -> Result<bool, String> {
    let Ok(hub_url) = std::env::var("ERGON_SUPPORT_HUB_URL") else {
        return Ok(false);
    };
    let hub_url = hub_url.trim();
    if hub_url.is_empty() {
        return Ok(false);
    }
    let target = resolve_hub_ingest_url(hub_url);
    let body_bytes =
        serde_json::to_vec(body_val).map_err(|e| format!("serialize hub relay: {e}"))?;

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(3))
        .timeout(Duration::from_secs(5))
        .build();
    let mut req = agent
        .post(&target)
        .set("Content-Type", "application/json");
    if let Ok(secret) = std::env::var("ERGON_SUPPORT_HUB_SECRET") {
        let s = secret.trim();
        if !s.is_empty() {
            let ts_secs = now_millis() / 1000;
            let nonce = format!(
                "hub-{}-{}",
                now_millis(),
                NEXT_TKT_SEQ.fetch_add(1, Ordering::SeqCst)
            );
            req = req
                .set("X-Ergon-Timestamp", &ts_secs.to_string())
                .set("X-Ergon-Delivery", &nonce)
                .set(
                    "X-Ergon-Signature",
                    &sign_hub_payload_with_meta(s, ts_secs, &nonce, &body_bytes),
                );
        }
    }
    match req.send_bytes(&body_bytes) {
        Ok(_) => Ok(true),
        Err(ureq::Error::Status(code, _)) => Err(format!("support hub returned HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("support hub transport error: {}", t.kind())),
    }
}

fn capture_ticket_snapshot(
    root_data_dir: &Path,
    ticket_id: &str,
    person_id: &str,
    node_id: Option<&str>,
) -> Option<(String, String)> {
    let mut b64_opt: Option<String> = None;
    if let Some(nid) = node_id {
        if let Ok(out) = desktop_control::execute_desktop_action(
            root_data_dir,
            person_id,
            false,
            Some(nid),
            "screenshot",
            &json!({}),
        ) {
            b64_opt = out.result["image_base64"].as_str().map(str::to_string);
        }
    }
    if b64_opt.is_none() && desktop_driver::should_use_sim(None) {
        b64_opt = Some(desktop_driver::encode_base64(desktop_driver::SIM_PNG_BYTES));
    }
    let b64 = b64_opt?;
    let bytes = desktop_driver::decode_base64(&b64).ok()?;
    let hash = sha256_hex(&bytes);
    let snap_dir = root_data_dir.join("company").join("ticket_snapshots");
    let _ = std::fs::create_dir_all(&snap_dir);
    let rel = format!("company/ticket_snapshots/{ticket_id}.png");
    let abs = root_data_dir.join(&rel);
    atomic_write_bytes_with_mode(&abs, &bytes, Some(0o600)).ok()?;
    Some((rel, hash))
}

fn write_ticket_diag_bundle(
    root_data_dir: &Path,
    ticket_id: &str,
    diagnostics: &Value,
) -> Option<String> {
    let dir = root_data_dir.join("company").join("ticket_diagnostics");
    let _ = std::fs::create_dir_all(&dir);
    let rel = format!("company/ticket_diagnostics/{ticket_id}.json");
    let abs = root_data_dir.join(&rel);
    let payload = json!({
        "ticket_id": ticket_id,
        "generated_ms": now_millis(),
        "diagnostics": diagnostics,
    });
    let bytes = serde_json::to_vec_pretty(&payload).ok()?;
    atomic_write_bytes_with_mode(&abs, &bytes, Some(0o600)).ok()?;
    Some(rel)
}

pub fn create_ticket(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person_id: &str,
    person_name: &str,
    args: &Value,
) -> Result<(SupportTicket, bool), String> {
    let title = args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("support ticket requires title")?;
    let description = args["description"]
        .as_str()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let raw_cat = args["category"]
        .as_str()
        .unwrap_or("other")
        .trim()
        .to_ascii_lowercase();
    let category = match raw_cat.as_str() {
        "machine" | "permission" | "software" | "network" => raw_cat,
        _ => "other".to_string(),
    };
    let raw_sev = args["severity"]
        .as_str()
        .unwrap_or("normal")
        .trim()
        .to_ascii_lowercase();
    let severity = match raw_sev.as_str() {
        "low" | "normal" | "high" | "urgent" => raw_sev,
        _ => "normal".to_string(),
    };
    let filed_by = match args["filed_by"].as_str().unwrap_or("employee") {
        "agent" => "agent".to_string(),
        _ => "employee".to_string(),
    };
    let thread_id = args["thread_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let include_diag = args["include_diagnostics"].as_bool().unwrap_or(true);
    let include_screen = args["include_screen"]
        .as_bool()
        .or_else(|| args["include_screenshot"].as_bool())
        .unwrap_or(false);
    let recent_failure = args["recent_failure"]
        .as_str()
        .or_else(|| args["recent_failure_summary"].as_str());

    let mut diagnostics = if include_diag {
        let mut base = build_sanitized_diagnostics(root_data_dir, person_id, recent_failure);
        if let Some(extra_diag) = args.get("diagnostics").filter(|v| v.is_object()) {
            let clean_extra = sanitize_diagnostics_value(extra_diag);
            if let (Some(b_obj), Some(e_obj)) = (base.as_object_mut(), clean_extra.as_object()) {
                for (k, v) in e_obj {
                    b_obj.insert(k.clone(), v.clone());
                }
            }
        }
        base
    } else {
        json!({})
    };

    let explicit_node_id = args["node_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            diagnostics["paired_node_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });

    let now = now_millis();
    let seq = NEXT_TKT_SEQ.fetch_add(1, Ordering::SeqCst);
    let provided_idem = args["idempotency_key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    // Pre-side-effect idempotency persistence BEFORE any upstream hub relay.
    let (ticket, already_existed, already_relayed) = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        if let Some(ref key) = provided_idem {
            if let Some(existing_id) = store.idempotency_keys.get(key).cloned() {
                if let Some(existing) = store.tickets.iter().find(|t| t.id == existing_id).cloned()
                {
                    let relayed = existing.relayed_to_hub;
                    (existing, true, relayed)
                } else {
                    return Err("idempotency record points to missing ticket".to_string());
                }
            } else {
                let id = format!("tkt-{now}-{seq}");
                let (screenshot_ref, diag_bundle_ref) = (
                    if include_screen {
                        capture_ticket_snapshot(root_data_dir, &id, person_id, explicit_node_id.as_deref())
                            .map(|(rel, hash)| {
                                if let Some(obj) = diagnostics.as_object_mut() {
                                    obj.insert("screen_snapshot_ref".to_string(), json!(rel));
                                    obj.insert("screen_sha256".to_string(), json!(hash));
                                }
                                rel
                            })
                    } else {
                        None
                    },
                    if include_diag {
                        write_ticket_diag_bundle(root_data_dir, &id, &diagnostics)
                    } else {
                        None
                    },
                );
                let t = SupportTicket {
                    id: id.clone(),
                    idempotency_key: key.clone(),
                    person_id: person_id.to_string(),
                    person_name: person_name.to_string(),
                    filed_by,
                    thread_id,
                    node_id: explicit_node_id,
                    remote_active: false,
                    title: sanitize_diagnostics_text(title),
                    description: sanitize_diagnostics_text(&description),
                    category,
                    severity,
                    status: "open".to_string(),
                    diagnostics,
                    screenshot_ref,
                    diagnostic_bundle_ref: diag_bundle_ref,
                    swarm_id: None,
                    comments: Vec::new(),
                    resolution: None,
                    resolved_by: None,
                    resolved_ms: None,
                    support_agent_steps: Vec::new(),
                    relayed_to_hub: false,
                    created_ms: now,
                    updated_ms: now,
                };
                store.idempotency_keys.insert(key.clone(), id);
                store.tickets.push(t.clone());
                store.save(root_data_dir)?;
                (t, false, false)
            }
        } else {
            let id = format!("tkt-{now}-{seq}");
            let idem = format!("idem-{id}");
            let (screenshot_ref, diag_bundle_ref) = (
                if include_screen {
                    capture_ticket_snapshot(root_data_dir, &id, person_id, explicit_node_id.as_deref())
                        .map(|(rel, hash)| {
                            if let Some(obj) = diagnostics.as_object_mut() {
                                obj.insert("screen_snapshot_ref".to_string(), json!(rel));
                                obj.insert("screen_sha256".to_string(), json!(hash));
                            }
                            rel
                        })
                } else {
                    None
                },
                if include_diag {
                    write_ticket_diag_bundle(root_data_dir, &id, &diagnostics)
                } else {
                    None
                },
            );
            let t = SupportTicket {
                id: id.clone(),
                idempotency_key: idem.clone(),
                person_id: person_id.to_string(),
                person_name: person_name.to_string(),
                filed_by,
                thread_id,
                node_id: explicit_node_id,
                remote_active: false,
                title: sanitize_diagnostics_text(title),
                description: sanitize_diagnostics_text(&description),
                category,
                severity,
                status: "open".to_string(),
                diagnostics,
                screenshot_ref,
                diagnostic_bundle_ref: diag_bundle_ref,
                swarm_id: None,
                comments: Vec::new(),
                resolution: None,
                resolved_by: None,
                resolved_ms: None,
                support_agent_steps: Vec::new(),
                relayed_to_hub: false,
                created_ms: now,
                updated_ms: now,
            };
            store.idempotency_keys.insert(idem, id);
            store.tickets.push(t.clone());
            store.save(root_data_dir)?;
            (t, false, false)
        }
    };

    let policy = crate::load_workspace_policy(person_data_dir);
    let mut final_ticket = ticket.clone();
    if !already_relayed && !policy.block_outbound_fetch && policy.profile != "air_gapped" {
        let has_hub_url = std::env::var("ERGON_SUPPORT_HUB_URL")
            .ok()
            .is_some_and(|u| !u.trim().is_empty());
        if has_hub_url && relay_ticket_to_hub(&ticket).is_ok() {
            let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
            let mut store = TicketsStore::load(root_data_dir);
            if let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket.id) {
                t.relayed_to_hub = true;
                t.updated_ms = now_millis();
                final_ticket = t.clone();
                let _ = store.save(root_data_dir);
            }
        } else if !already_existed {
            // Queue in durable local outbox for reliable sync when tunnel/hub connects
            let _ = remote_tunnel::enqueue_outbox(
                root_data_dir,
                "ticket.sync",
                "hub",
                json!({ "idempotency_key": ticket.idempotency_key, "ticket": ticket.to_json() }),
            );
        }
    }

    if !already_existed {
        crate::improve::signal_in(root_data_dir, "support", &format!("ticket:{}", final_ticket.category), person_id);
    }
    Ok((final_ticket, already_existed))
}

pub fn ingest_ticket(root_data_dir: &Path, payload: &Value) -> Result<(SupportTicket, bool), String> {
    let raw_ticket = if payload.get("ticket").is_some_and(|v| v.is_object()) {
        &payload["ticket"]
    } else {
        payload
    };
    let mut t = SupportTicket::from_json(raw_ticket)
        .ok_or("ingest requires ticket object with non-empty id")?;
    let idem_key = payload["idempotency_key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&t.idempotency_key)
        .to_string();
    t.idempotency_key = idem_key.clone();
    t.diagnostics = sanitize_diagnostics_value(&t.diagnostics);
    t.title = sanitize_diagnostics_text(&t.title);
    t.description = sanitize_diagnostics_text(&t.description);

    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut store = TicketsStore::load(root_data_dir);
    if let Some(existing_id) = store.idempotency_keys.get(&idem_key).cloned() {
        if let Some(existing) = store.tickets.iter().find(|x| x.id == existing_id).cloned() {
            return Ok((existing, true));
        }
    }
    if let Some(existing) = store.tickets.iter().find(|x| x.id == t.id).cloned() {
        store.idempotency_keys.insert(idem_key, existing.id.clone());
        store.save(root_data_dir)?;
        return Ok((existing, true));
    }
    store.idempotency_keys.insert(idem_key, t.id.clone());
    store.tickets.push(t.clone());
    store.save(root_data_dir)?;
    Ok((t, false))
}

pub fn get_ticket(root_data_dir: &Path, ticket_id: &str) -> Option<SupportTicket> {
    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    TicketsStore::load(root_data_dir)
        .tickets
        .into_iter()
        .find(|t| t.id == ticket_id)
}

pub fn list_tickets(root_data_dir: &Path, person_id: &str, is_admin: bool) -> Vec<SupportTicket> {
    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut items = TicketsStore::load(root_data_dir).tickets;
    if !is_admin {
        items.retain(|t| t.person_id == person_id);
    }
    items.sort_by(|a, b| b.created_ms.cmp(&a.created_ms));
    items
}

pub fn push_ticket_to_remote_node_or_outbox(root_data_dir: &Path, ticket: &SupportTicket) {
    let payload = json!({
        "idempotency_key": ticket.idempotency_key,
        "ticket": ticket.to_json(),
    });
    if let Some(ref nid) = ticket.node_id {
        if remote_tunnel::is_node_connected(nid)
            && remote_tunnel::rpc_call_from_control(
                nid,
                "ticket.sync",
                payload.clone(),
                "hub",
                "admin",
                Some(&ticket.id),
                5_000,
            )
            .is_ok()
        {
            return;
        }
        let _ = remote_tunnel::enqueue_outbox(root_data_dir, "ticket.sync", nid, payload);
    }
}

pub fn notify_employee_thread_of_ticket(data_dir: &Path, saved: &SupportTicket) {
    let Some(ref res_text) = saved.resolution else {
        return;
    };
    let clean_res = scrub_user_text(res_text);
    let prefix = format!("IT Support Update for \"{}\" ({})", saved.title, saved.id);
    let msg = format!("{prefix}: {clean_res}");
    let person_dir = data_dir.join("people").join(&saved.person_id);
    let person_threads = person_dir.join("threads.json");
    let root_threads = data_dir.join("threads.json");
    let target_path = if person_threads.is_file()
        || (!saved.person_id.is_empty() && saved.person_id != "default" && person_dir.is_dir())
    {
        person_threads
    } else {
        root_threads
    };
    let mut thread_store = Store::load(&target_path);
    let target_tid = saved.thread_id.as_deref().unwrap_or("main");
    let ensured = thread_store.ensure_thread(target_tid);
    let already_posted = thread_store
        .thread_json(&ensured)
        .and_then(|tj| tj["messages"].as_array().cloned())
        .is_some_and(|msgs| {
            msgs.iter()
                .any(|m| m["content"].as_str().unwrap_or("").contains(&prefix))
        });
    if !already_posted {
        thread_store.push(&ensured, "assistant", &msg);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn update_ticket_lifecycle(
    root_data_dir: &Path,
    ticket_id: &str,
    status: &str,
    remote_active: Option<bool>,
    swarm_id: Option<&str>,
    steps: Option<Vec<Value>>,
    resolution: Option<&str>,
    resolved_by: Option<&str>,
    events: Option<&RunEventBus>,
) -> Result<SupportTicket, (u16, String)> {
    let updated = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
            return Err((404, format!("ticket '{ticket_id}' not found")));
        };
        let now = now_millis();
        t.status = status.to_string();
        if let Some(ra) = remote_active {
            t.remote_active = ra;
        }
        if let Some(sid) = swarm_id {
            t.swarm_id = Some(sid.to_string());
        }
        if let Some(st) = steps {
            t.support_agent_steps = st;
        }
        if let Some(res) = resolution {
            t.resolution = Some(scrub_user_text(res));
        }
        if let Some(rb) = resolved_by {
            t.resolved_by = Some(rb.to_string());
        }
        if status == "resolved" {
            t.resolved_ms = Some(now);
            t.remote_active = false;
        }
        t.updated_ms = now;
        let copy = t.clone();
        store.save(root_data_dir).map_err(|e| (500, e))?;
        copy
    };
    if matches!(updated.status.as_str(), "resolved" | "escalated_human") {
        notify_employee_thread_of_ticket(root_data_dir, &updated);
    }
    publish_ticket_updated(events, &updated);
    Ok(updated)
}

/// Apply bidirectional ticket sync received over the reverse tunnel (Hub <-> Employee).
/// Also posts plain-English resolutions directly into the employee's main thread.
pub fn apply_hub_ticket_sync(
    data_dir: &Path,
    payload: &Value,
    events: Option<&RunEventBus>,
) -> Result<SupportTicket, String> {
    let raw_ticket = if payload.get("ticket").is_some_and(|v| v.is_object()) {
        &payload["ticket"]
    } else {
        payload
    };
    let mut incoming = SupportTicket::from_json(raw_ticket)
        .ok_or("ticket.sync requires ticket object with id")?;
    incoming.title = sanitize_diagnostics_text(&incoming.title);
    incoming.description = sanitize_diagnostics_text(&incoming.description);
    if let Some(ref res) = incoming.resolution {
        incoming.resolution = Some(scrub_user_text(res));
    }

    let (saved, should_notify_thread) = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(data_dir);
        let mut newly_resolved = false;
        if let Some(existing) = store.tickets.iter_mut().find(|t| t.id == incoming.id) {
            let prev_status = existing.status.clone();
            existing.status = incoming.status.clone();
            existing.remote_active = incoming.remote_active;
            if incoming.swarm_id.is_some() {
                existing.swarm_id = incoming.swarm_id.clone();
            }
            if !incoming.support_agent_steps.is_empty() {
                existing.support_agent_steps = incoming.support_agent_steps.clone();
            }
            if incoming.resolution.is_some() {
                existing.resolution = incoming.resolution.clone();
            }
            if incoming.resolved_by.is_some() {
                existing.resolved_by = incoming.resolved_by.clone();
            }
            if incoming.resolved_ms.is_some() {
                existing.resolved_ms = incoming.resolved_ms;
            }
            for c in &incoming.comments {
                if !existing.comments.iter().any(|ec| ec.id == c.id) {
                    existing.comments.push(c.clone());
                }
            }
            existing.updated_ms = incoming.updated_ms.max(now_millis());
            if prev_status != "resolved"
                && (existing.status == "resolved" || existing.status == "escalated_human")
                && existing.resolution.is_some()
            {
                newly_resolved = true;
            }
            let copy = existing.clone();
            store.save(data_dir)?;
            (copy, newly_resolved)
        } else {
            store
                .idempotency_keys
                .insert(incoming.idempotency_key.clone(), incoming.id.clone());
            if (incoming.status == "resolved" || incoming.status == "escalated_human")
                && incoming.resolution.is_some()
            {
                newly_resolved = true;
            }
            store.tickets.push(incoming.clone());
            store.save(data_dir)?;
            (incoming, newly_resolved)
        }
    };

    if should_notify_thread {
        notify_employee_thread_of_ticket(data_dir, &saved);
    }

    publish_ticket_updated(events, &saved);
    Ok(saved)
}

pub fn add_comment(
    root_data_dir: &Path,
    ticket_id: &str,
    actor_person_id: &str,
    actor_name: &str,
    is_admin: bool,
    body: &str,
) -> Result<SupportTicket, (u16, String)> {
    let body = body.trim();
    if body.is_empty() {
        return Err((400, "comment body is required".to_string()));
    }
    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut store = TicketsStore::load(root_data_dir);
    let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
        return Err((404, format!("ticket '{ticket_id}' not found")));
    };
    if !is_admin && t.person_id != actor_person_id {
        return Err((
            403,
            "forbidden: cannot comment on another employee's support ticket".to_string(),
        ));
    }
    let now = now_millis();
    let seq = NEXT_TKT_SEQ.fetch_add(1, Ordering::SeqCst);
    t.comments.push(TicketComment {
        id: format!("tc-{now}-{seq}"),
        ts_ms: now,
        author_person_id: actor_person_id.to_string(),
        author_name: actor_name.to_string(),
        author_role: if is_admin { "admin" } else { "employee" }.to_string(),
        body: sanitize_diagnostics_text(body),
    });
    t.updated_ms = now;
    let updated = t.clone();
    store
        .save(root_data_dir)
        .map_err(|e| (500, e))?;
    Ok(updated)
}

pub fn resolve_ticket(
    root_data_dir: &Path,
    ticket_id: &str,
    resolved_by: &str,
    resolution: &str,
) -> Result<SupportTicket, (u16, String)> {
    let updated = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
            return Err((404, format!("ticket '{ticket_id}' not found")));
        };
        let now = now_millis();
        t.status = "resolved".to_string();
        t.remote_active = false;
        t.resolution = Some(scrub_user_text(if resolution.trim().is_empty() {
            "Resolved by support administrator."
        } else {
            resolution.trim()
        }));
        t.resolved_by = Some(resolved_by.to_string());
        t.resolved_ms = Some(now);
        t.updated_ms = now;
        let copy = t.clone();
        store.save(root_data_dir).map_err(|e| (500, e))?;
        copy
    };
    push_ticket_to_remote_node_or_outbox(root_data_dir, &updated);
    Ok(updated)
}

pub fn run_support_agent(
    root_data_dir: &Path,
    cfg: &Config,
    ticket_id: &str,
    admin_person_id: &str,
    events: Option<&RunEventBus>,
) -> Result<Value, (u16, String)> {
    crate::ticket_solver::solve_ticket_sync(
        root_data_dir,
        cfg,
        ticket_id,
        admin_person_id,
        events,
        None,
    )
}
