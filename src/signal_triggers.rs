//! Declarative Business Signal Triggers (`signal_triggers.rs`).
//!
//! Supports deterministic trigger rules (`invoice_received`, `support_spike`,
//! `renewal_window`, `sla_breach`, `file_dropped`) stored in
//! `<root_data_dir>/company/signal_rules.json` (`0600`) and bounded signal
//! events in `<root_data_dir>/company/signal_events.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SIGNAL_SEQ: AtomicU64 = AtomicU64::new(1);

pub const SUPPORTED_SIGNALS: &[&str] = &[
    "invoice_received",
    "support_spike",
    "renewal_window",
    "sla_breach",
    "file_dropped",
];

pub fn signal_rules_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("signal_rules.json")
}

pub fn signal_events_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("signal_events.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignalRule {
    pub id: String,
    pub name: String,
    pub event_type: String,
    pub condition: String,
    pub action_prompt: String,
    pub target_goal_id: Option<String>,
    pub enabled: bool,
    pub created_by: String,
    pub created_ms: u64,
    pub trigger_count: u64,
    pub last_triggered_ms: Option<u64>,
}

impl SignalRule {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "event_type": self.event_type,
            "event_kind": self.event_type,
            "condition": self.condition,
            "action_prompt": self.action_prompt,
            "target_goal_id": self.target_goal_id,
            "enabled": self.enabled,
            "created_by": self.created_by,
            "created_ms": self.created_ms,
            "trigger_count": self.trigger_count,
            "last_triggered_ms": self.last_triggered_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let name = v["name"].as_str()?.trim().to_string();
        let event_type = v["event_type"]
            .as_str()
            .or_else(|| v["event_kind"].as_str())?
            .trim()
            .to_string();
        if id.is_empty() || name.is_empty() || event_type.is_empty() {
            return None;
        }
        Some(Self {
            id,
            name,
            event_type,
            condition: v["condition"].as_str().unwrap_or("").to_string(),
            action_prompt: v["action_prompt"].as_str().unwrap_or("").to_string(),
            target_goal_id: v["target_goal_id"].as_str().map(str::to_string),
            enabled: v["enabled"].as_bool().unwrap_or(true),
            created_by: v["created_by"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            trigger_count: v["trigger_count"].as_u64().unwrap_or(0),
            last_triggered_ms: v["last_triggered_ms"].as_u64(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SignalEvent {
    pub id: String,
    pub event_type: String,
    pub summary: String,
    pub matched_rule_ids: Vec<String>,
    pub ts_ms: u64,
}

impl SignalEvent {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "event_type": self.event_type,
            "summary": self.summary,
            "matched_rule_ids": self.matched_rule_ids,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            event_type: v["event_type"].as_str()?.to_string(),
            summary: v["summary"].as_str().unwrap_or("").to_string(),
            matched_rule_ids: crate::playbooks::str_array(&v["matched_rule_ids"]),
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
        })
    }
}

/// One lock per company, held on its rules file; the events file only changes while it is held.
fn with_signal_lock<T>(root_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(signal_rules_path(root_data_dir));
    f()
}

fn load_rules_unlocked(root_data_dir: &Path) -> Vec<SignalRule> {
    let Ok(raw) = std::fs::read_to_string(signal_rules_path(root_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["rules"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(SignalRule::from_json).collect())
        .unwrap_or_default()
}

fn save_rules_unlocked(root_data_dir: &Path, rules: &[SignalRule]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "rules": rules.iter().map(SignalRule::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize signal_rules.json: {e}"))?;
    atomic_write_bytes_with_mode(&signal_rules_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write signal_rules.json: {e}"))
}

fn load_events_unlocked(root_data_dir: &Path) -> Vec<SignalEvent> {
    let Ok(raw) = std::fs::read_to_string(signal_events_path(root_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["events"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(SignalEvent::from_json).collect())
        .unwrap_or_default()
}

fn save_events_unlocked(root_data_dir: &Path, events: &[SignalEvent]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "events": events.iter().map(SignalEvent::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize signal_events.json: {e}"))?;
    atomic_write_bytes_with_mode(&signal_events_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write signal_events.json: {e}"))
}

pub fn normalize_event_type(raw: &str) -> Result<&'static str, String> {
    let norm = raw.trim().to_ascii_lowercase();
    SUPPORTED_SIGNALS
        .iter()
        .copied()
        .find(|s| *s == norm)
        .ok_or_else(|| {
            format!(
                "unsupported event_type '{raw}': expected one of {}",
                SUPPORTED_SIGNALS.join(", ")
            )
        })
}

fn clean_text(field: &str, raw: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} is required"));
    }
    if contains_secret_pattern(trimmed) || contains_host_path(trimmed) {
        return Err(format!(
            "{field} rejected: cannot contain secrets or local host paths"
        ));
    }
    Ok(crate::tools::truncate(
        &crate::contracts::scrub_user_text(trimmed),
        max_len,
    ))
}

pub fn list_rules_and_events(root_data_dir: &Path) -> (Vec<SignalRule>, Vec<SignalEvent>) {
    with_signal_lock(root_data_dir, || {
        let rules = load_rules_unlocked(root_data_dir);
        let events = load_events_unlocked(root_data_dir);
        (rules, events)
    })
}

pub fn create_rule(
    root_data_dir: &Path,
    creator_id: &str,
    payload: &Value,
) -> Result<SignalRule, String> {
    let name = clean_text("name", payload["name"].as_str().unwrap_or(""), 100)?;
    let event_type = normalize_event_type(
        payload["event_type"]
            .as_str()
            .or_else(|| payload["event_kind"].as_str())
            .unwrap_or(""),
    )?;
    let action_prompt = clean_text(
        "action_prompt",
        payload["action_prompt"]
            .as_str()
            .or_else(|| payload["prompt"].as_str())
            .unwrap_or(""),
        320,
    )?;
    let condition = payload["condition"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_text("condition", s, 160))
        .transpose()?
        .unwrap_or_default();
    let target_goal_id = payload["target_goal_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let enabled = payload["enabled"].as_bool().unwrap_or(true);

    let now_ms = now_millis();
    let seq = SIGNAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let rule = SignalRule {
        id: format!("sig-{now_ms}-{seq}"),
        name,
        event_type: event_type.to_string(),
        condition,
        action_prompt,
        target_goal_id,
        enabled,
        created_by: creator_id.to_string(),
        created_ms: now_ms,
        trigger_count: 0,
        last_triggered_ms: None,
    };

    with_signal_lock(root_data_dir, || {
        let mut rules = load_rules_unlocked(root_data_dir);
        rules.push(rule.clone());
        save_rules_unlocked(root_data_dir, &rules)?;
        Ok(rule)
    })
}

pub fn emit_signal(
    root_data_dir: &Path,
    event_type_raw: &str,
    payload: &Value,
) -> Result<(SignalEvent, Vec<SignalRule>), String> {
    let event_type = normalize_event_type(event_type_raw)?;
    let raw_summary = payload["summary"]
        .as_str()
        .or_else(|| payload["detail"].as_str())
        .unwrap_or(event_type);
    let summary = clean_text("summary", raw_summary, 240)?;
    let summary_low = summary.to_ascii_lowercase();
    let payload_low = payload.to_string().to_ascii_lowercase();

    with_signal_lock(root_data_dir, || {
        let now_ms = now_millis();
        let mut rules = load_rules_unlocked(root_data_dir);
        let mut matched = Vec::new();
        let mut matched_ids = Vec::new();

        for rule in &mut rules {
            if !rule.enabled || rule.event_type != event_type {
                continue;
            }
            let cond_ok = if rule.condition.trim().is_empty() {
                true
            } else {
                let c_low = rule.condition.to_ascii_lowercase();
                summary_low.contains(&c_low) || payload_low.contains(&c_low)
            };
            if cond_ok {
                rule.trigger_count = rule.trigger_count.saturating_add(1);
                rule.last_triggered_ms = Some(now_ms);
                matched_ids.push(rule.id.clone());
                matched.push(rule.clone());
            }
        }
        if !matched.is_empty() {
            save_rules_unlocked(root_data_dir, &rules)?;
        }

        let seq = SIGNAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let ev = SignalEvent {
            id: format!("sigev-{now_ms}-{seq}"),
            event_type: event_type.to_string(),
            summary,
            matched_rule_ids: matched_ids,
            ts_ms: now_ms,
        };
        let mut events = load_events_unlocked(root_data_dir);
        events.push(ev.clone());
        if events.len() > 100 {
            let drop_n = events.len() - 100;
            events.drain(0..drop_n);
        }
        save_events_unlocked(root_data_dir, &events)?;
        Ok((ev, matched))
    })
}
