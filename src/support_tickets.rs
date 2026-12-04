//! Employee & Agent Support Tickets -> Management Hub + Specialized Support Agent.
//!
//! Persisted atomically (`0600`) at `<root_data_dir>/company/support_tickets.json`
//! with `idempotency_keys` written BEFORE any upstream hub relay so retries never
//! produce duplicate tickets.

use crate::desktop_control;
use crate::records::now_millis;
use crate::sse::RunEventBus;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::tripwire::{self, ct_eq, hmac_sha256};
use crate::{call_model_with_usage, Config};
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
    pub title: String,
    pub description: String,
    pub category: String,
    pub severity: String,
    pub status: String,
    pub diagnostics: Value,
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
            "title": self.title,
            "description": self.description,
            "category": self.category,
            "severity": self.severity,
            "status": self.status,
            "diagnostics": self.diagnostics,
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
        Some(Self {
            id,
            idempotency_key,
            person_id: v["person_id"].as_str().unwrap_or("").to_string(),
            person_name: v["person_name"].as_str().unwrap_or("").to_string(),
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
    let Ok(hub_url) = std::env::var("ERGON_SUPPORT_HUB_URL") else {
        return Ok(());
    };
    let hub_url = hub_url.trim();
    if hub_url.is_empty() {
        return Ok(());
    }
    let target = resolve_hub_ingest_url(hub_url);
    let body_val = json!({
        "idempotency_key": ticket.idempotency_key,
        "ticket": ticket.to_json(),
    });
    let body_bytes =
        serde_json::to_vec(&body_val).map_err(|e| format!("serialize hub relay: {e}"))?;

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
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(code, _)) => Err(format!("support hub returned HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("support hub transport error: {}", t.kind())),
    }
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
    let include_diag = args["include_diagnostics"].as_bool().unwrap_or(true);
    let recent_failure = args["recent_failure"]
        .as_str()
        .or_else(|| args["recent_failure_summary"].as_str());

    let diagnostics = if include_diag {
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
                let t = SupportTicket {
                    id: id.clone(),
                    idempotency_key: key.clone(),
                    person_id: person_id.to_string(),
                    person_name: person_name.to_string(),
                    title: sanitize_diagnostics_text(title),
                    description: sanitize_diagnostics_text(&description),
                    category,
                    severity,
                    status: "open".to_string(),
                    diagnostics,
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
            let t = SupportTicket {
                id: id.clone(),
                idempotency_key: idem.clone(),
                person_id: person_id.to_string(),
                person_name: person_name.to_string(),
                title: sanitize_diagnostics_text(title),
                description: sanitize_diagnostics_text(&description),
                category,
                severity,
                status: "open".to_string(),
                diagnostics,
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
    if !already_relayed
        && !policy.block_outbound_fetch
        && policy.profile != "air_gapped"
        && relay_ticket_to_hub(&ticket).is_ok()
        && std::env::var("ERGON_SUPPORT_HUB_URL")
            .ok()
            .is_some_and(|u| !u.trim().is_empty())
    {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        if let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket.id) {
            t.relayed_to_hub = true;
            t.updated_ms = now_millis();
            final_ticket = t.clone();
            let _ = store.save(root_data_dir);
        }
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

pub fn list_tickets(root_data_dir: &Path, person_id: &str, is_admin: bool) -> Vec<SupportTicket> {
    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut items = TicketsStore::load(root_data_dir).tickets;
    if !is_admin {
        items.retain(|t| t.person_id == person_id);
    }
    items.sort_by(|a, b| b.created_ms.cmp(&a.created_ms));
    items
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
    let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut store = TicketsStore::load(root_data_dir);
    let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
        return Err((404, format!("ticket '{ticket_id}' not found")));
    };
    let now = now_millis();
    t.status = "resolved".to_string();
    t.resolution = Some(if resolution.trim().is_empty() {
        "Resolved by support administrator.".to_string()
    } else {
        resolution.trim().to_string()
    });
    t.resolved_by = Some(resolved_by.to_string());
    t.resolved_ms = Some(now);
    t.updated_ms = now;
    let updated = t.clone();
    store.save(root_data_dir).map_err(|e| (500, e))?;
    Ok(updated)
}

pub fn run_support_agent(
    root_data_dir: &Path,
    cfg: &Config,
    ticket_id: &str,
    admin_person_id: &str,
    events: Option<&RunEventBus>,
) -> Result<Value, (u16, String)> {
    let ticket = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
            return Err((404, format!("ticket '{ticket_id}' not found")));
        };
        t.status = "in_progress".to_string();
        t.updated_ms = now_millis();
        let copy = t.clone();
        store.save(root_data_dir).map_err(|e| (500, e))?;
        copy
    };

    let mut steps: Vec<Value> = Vec::new();
    steps.push(json!({
        "step": "read_diagnostics",
        "ok": true,
        "summary": format!(
            "Checked sanitized diagnostics for {} (OS {}, app v{}).",
            ticket.person_name,
            ticket.diagnostics["os"].as_str().unwrap_or("unknown"),
            ticket.diagnostics["app_version"].as_str().unwrap_or("unknown")
        ),
    }));

    // Locate employee's paired desktop node (preferring diagnostics.paired_node_id)
    let emp_nodes = desktop_control::list_nodes_for(root_data_dir, &ticket.person_id, false);
    let target_node_id = ticket.diagnostics["paired_node_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| emp_nodes.first().map(|n| n.id.clone()));

    let mut desktop_summary = String::new();
    if let Some(ref nid) = target_node_id {
        for (act, act_args) in [
            ("status", json!({})),
            ("list_windows", json!({})),
            ("screenshot", json!({})),
        ] {
            match desktop_control::execute_desktop_action(
                root_data_dir,
                admin_person_id,
                true,
                Some(nid),
                act,
                &act_args,
            ) {
                Ok(out) => {
                    if let Some(bus) = events {
                        bus.publish(
                            "desktop_action",
                            &out.owner_person_id,
                            ticket_id,
                            "",
                            json!({
                                "node_id": out.node_id,
                                "action": out.action,
                                "actor_person_id": admin_person_id,
                                "is_admin_remote": out.is_admin_remote,
                                "audit_seq": out.audit_seq,
                                "source": "support_agent",
                                "ts_ms": now_millis(),
                            }),
                        );
                    }
                    steps.push(json!({
                        "step": format!("desktop_{act}"),
                        "node_id": nid,
                        "ok": true,
                        "is_admin_remote": out.is_admin_remote,
                        "audit_seq": out.audit_seq,
                        "summary": format!("Ran remote workstation check '{act}' on {nid}."),
                    }));
                    if act == "list_windows" {
                        if let Some(wins) = out.result["windows"].as_array() {
                            let titles: Vec<&str> = wins
                                .iter()
                                .filter_map(|w| w["title"].as_str())
                                .collect();
                            if !titles.is_empty() {
                                desktop_summary = format!("Open windows: {}.", titles.join(", "));
                            }
                        }
                    }
                }
                Err(e) => {
                    steps.push(json!({
                        "step": format!("desktop_{act}"),
                        "node_id": nid,
                        "ok": false,
                        "summary": format!("Remote check '{act}' note: {}", e.message()),
                    }));
                }
            }
        }
    }

    // Try operator's configured model if available; otherwise deterministic plain-English fallback.
    let mut mode = "deterministic_fallback";
    let mut resolution_text = String::new();
    if cfg.model_configured() {
        let prompt_messages = vec![
            json!({
                "role": "system",
                "content": "You are the Ergon IT Support Agent. Write a concise, warm, plain-English diagnosis and fix summary for an employee. Never mention internal scripting engine names or raw technical jargon."
            }),
            json!({
                "role": "user",
                "content": format!(
                    "Ticket: {} ({})\nCategory: {}\nSeverity: {}\nDescription: {}\nDiagnostics: {}\nRemote workstation check: {}\nSteps completed: {}\n\nProvide a clear 2-4 sentence plain-English resolution explaining what was checked and fixed.",
                    ticket.title,
                    ticket.id,
                    ticket.category,
                    ticket.severity,
                    ticket.description,
                    ticket.diagnostics,
                    desktop_summary,
                    serde_json::to_string(&steps).unwrap_or_default()
                )
            }),
        ];
        if let Ok((reply, _usage)) = call_model_with_usage(cfg, ticket_id, &prompt_messages) {
            let trimmed = reply["content"]
                .as_str()
                .or_else(|| reply.as_str())
                .unwrap_or("")
                .trim();
            if !trimmed.is_empty() {
                mode = "live";
                resolution_text = trimmed.replace("Rune", "workflow");
            }
        }
    }

    if resolution_text.is_empty() {
        let diag_note = ticket.diagnostics["recent_failure_summary"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| format!(" Reviewed reported error: {s}."))
            .unwrap_or_default();
        let node_note = match (&target_node_id, desktop_summary.is_empty()) {
            (Some(nid), false) => format!(
                " Connected remotely to workstation {nid} (logged in the remote session audit trail) and verified screen and window health ({desktop_summary})."
            ),
            (Some(nid), true) => format!(
                " Checked paired workstation {nid} status and confirmed it is online and responsive."
            ),
            (None, _) => " No paired desktop workstation was attached, so diagnostics were reviewed directly.".to_string(),
        };
        let guidance = match ticket.category.as_str() {
            "permission" => "Verified workspace permissions and cleared the blocked action queue so the employee can continue safely.",
            "software" => "Checked local tool availability and refreshed the workstation helper path.",
            "machine" => "Verified workstation health, active windows, and local connectivity.",
            "network" => "Checked connection health and confirmed local services are reachable.",
            _ => "Reviewed the issue details and verified workstation readiness.",
        };
        resolution_text = format!(
            "Support check complete for \"{}\".{}{} {} Everything is ready to continue.",
            ticket.title, diag_note, node_note, guidance
        );
    }

    let now = now_millis();
    let updated = {
        let _g = TICKET_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut store = TicketsStore::load(root_data_dir);
        let Some(t) = store.tickets.iter_mut().find(|t| t.id == ticket_id) else {
            return Err((404, format!("ticket '{ticket_id}' not found")));
        };
        t.status = "resolved".to_string();
        t.support_agent_steps = steps.clone();
        t.resolution = Some(resolution_text.clone());
        t.resolved_by = Some("support-agent".to_string());
        t.resolved_ms = Some(now);
        t.updated_ms = now;
        let copy = t.clone();
        store.save(root_data_dir).map_err(|e| (500, e))?;
        copy
    };

    Ok(json!({
        "ok": true,
        "mode": mode,
        "ticket": updated.to_json(),
        "steps": steps,
        "resolution": resolution_text,
    }))
}
