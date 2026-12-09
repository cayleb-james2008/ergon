//! Declarative Business Signal Triggers (`signal_triggers.rs`).
//!
//! Supports deterministic trigger rules (`invoice_received`, `support_spike`,
//! `renewal_window`, `sla_breach`, `file_dropped`, `workflow_step_done`) stored in
//! `<root_data_dir>/company/signal_rules.json` (`0600`) and bounded, deduplicated
//! signal events in `<root_data_dir>/company/signal_events.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::library::Library;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::tripwire::sha256_hex;
use crate::Config;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

static SIGNAL_SEQ: AtomicU64 = AtomicU64::new(1);
const MAX_SEEN_KEYS: usize = 2000;

pub const SUPPORTED_SIGNALS: &[&str] = &[
    "invoice_received",
    "support_spike",
    "renewal_window",
    "sla_breach",
    "file_dropped",
    "workflow_step_done",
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
    pub target_workflow_id: Option<String>,
    pub target_handoff_to: Option<String>,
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
            "target_workflow_id": self.target_workflow_id,
            "target_handoff_to": self.target_handoff_to,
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
            target_workflow_id: v["target_workflow_id"].as_str().map(str::to_string),
            target_handoff_to: v["target_handoff_to"].as_str().map(str::to_string),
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
    pub event_key: String,
    pub summary: String,
    pub matched_rule_ids: Vec<String>,
    pub dispatches: Vec<Value>,
    pub ts_ms: u64,
}

impl SignalEvent {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "event_type": self.event_type,
            "event_key": self.event_key,
            "summary": self.summary,
            "matched_rule_ids": self.matched_rule_ids,
            "dispatches": self.dispatches,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v["id"].as_str()?.to_string(),
            event_type: v["event_type"].as_str()?.to_string(),
            event_key: v["event_key"].as_str().unwrap_or("").to_string(),
            summary: v["summary"].as_str().unwrap_or("").to_string(),
            matched_rule_ids: crate::playbooks::str_array(&v["matched_rule_ids"]),
            dispatches: v["dispatches"].as_array().cloned().unwrap_or_default(),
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

fn load_events_and_keys_unlocked(root_data_dir: &Path) -> (Vec<SignalEvent>, BTreeMap<String, u64>) {
    let Ok(raw) = std::fs::read_to_string(signal_events_path(root_data_dir)) else {
        return (Vec::new(), BTreeMap::new());
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return (Vec::new(), BTreeMap::new());
    };
    let events = v["events"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(SignalEvent::from_json).collect())
        .unwrap_or_default();
    let seen_keys: BTreeMap<String, u64> = v["seen_keys"]
        .as_object()
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, ts)| ts.as_u64().map(|t| (k.clone(), t)))
                .collect()
        })
        .unwrap_or_default();
    (events, seen_keys)
}

fn save_events_and_keys_unlocked(
    root_data_dir: &Path,
    events: &[SignalEvent],
    seen_keys: &BTreeMap<String, u64>,
) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "events": events.iter().map(SignalEvent::to_json).collect::<Vec<_>>(),
        "seen_keys": seen_keys,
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

pub fn has_enabled_rules(root_data_dir: &Path) -> bool {
    if !signal_rules_path(root_data_dir).exists() {
        return false;
    }
    with_signal_lock(root_data_dir, || {
        load_rules_unlocked(root_data_dir)
            .into_iter()
            .any(|r| r.enabled)
    })
}

pub fn list_rules_and_events(root_data_dir: &Path) -> (Vec<SignalRule>, Vec<SignalEvent>) {
    with_signal_lock(root_data_dir, || {
        let rules = load_rules_unlocked(root_data_dir);
        let (events, _) = load_events_and_keys_unlocked(root_data_dir);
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
    let target_workflow_id = payload["target_workflow_id"]
        .as_str()
        .or_else(|| payload["workflow_id"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_text("target_workflow_id", s, 120))
        .transpose()?;
    let raw_handoff = payload["target_handoff_to"]
        .as_str()
        .or_else(|| payload["handoff_to"].as_str())
        .or_else(|| payload["to"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_text("target_handoff_to", s, 120))
        .transpose()?;
    let target_handoff_to = raw_handoff.or_else(|| {
        payload["target_role"]
            .as_str()
            .or_else(|| payload["role"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|r| clean_text("target_role", r, 80).ok())
            .map(|r| {
                if r.to_ascii_lowercase().starts_with("role:") {
                    r
                } else {
                    format!("role:{r}")
                }
            })
    });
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
        target_workflow_id,
        target_handoff_to,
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

fn rule_matches(rule: &SignalRule, event_type: &str, summary_low: &str, payload_low: &str) -> bool {
    if !rule.enabled || rule.event_type != event_type {
        return false;
    }
    if rule.condition.trim().is_empty() {
        return true;
    }
    let c_low = rule.condition.to_ascii_lowercase();
    summary_low.contains(&c_low) || payload_low.contains(&c_low)
}

fn deterministic_event_key(event_type: &str, summary: &str, payload: &Value) -> String {
    if let Some(explicit) = payload["event_key"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return crate::tools::truncate(explicit, 160);
    }
    let src = payload["source_id"]
        .as_str()
        .or_else(|| payload["id"].as_str())
        .or_else(|| payload["sha256"].as_str())
        .unwrap_or("");
    let digest = sha256_hex(format!("{event_type}|{src}|{summary}").as_bytes());
    format!("{event_type}:{}", &digest[..24])
}

/// Emit a signal event with deterministic `event_key` deduplication.
/// Returns `(event, matched_rules, deduplicated)`.
pub fn emit_signal_with_dedup(
    root_data_dir: &Path,
    event_type_raw: &str,
    payload: &Value,
) -> Result<(SignalEvent, Vec<SignalRule>, bool), String> {
    let event_type = normalize_event_type(event_type_raw)?;
    let raw_summary = payload["summary"]
        .as_str()
        .or_else(|| payload["detail"].as_str())
        .unwrap_or(event_type);
    let summary = clean_text("summary", raw_summary, 240)?;
    let event_key = deterministic_event_key(event_type, &summary, payload);
    let summary_low = summary.to_ascii_lowercase();
    let payload_low = payload.to_string().to_ascii_lowercase();

    with_signal_lock(root_data_dir, || {
        let now_ms = now_millis();
        let (mut events, mut seen_keys) = load_events_and_keys_unlocked(root_data_dir);
        if seen_keys.contains_key(&event_key) {
            let dedup_ev = SignalEvent {
                id: format!("sigev-dedup-{now_ms}"),
                event_type: event_type.to_string(),
                event_key,
                summary,
                matched_rule_ids: Vec::new(),
                dispatches: Vec::new(),
                ts_ms: now_ms,
            };
            return Ok((dedup_ev, Vec::new(), true));
        }

        let mut rules = load_rules_unlocked(root_data_dir);
        let mut matched = Vec::new();
        let mut matched_ids = Vec::new();

        for rule in &mut rules {
            if rule_matches(rule, event_type, &summary_low, &payload_low) {
                rule.trigger_count = rule.trigger_count.saturating_add(1);
                rule.last_triggered_ms = Some(now_ms);
                matched_ids.push(rule.id.clone());
                matched.push(rule.clone());
            }
        }
        if !matched.is_empty() {
            save_rules_unlocked(root_data_dir, &rules)?;
        }

        seen_keys.insert(event_key.clone(), now_ms);
        if seen_keys.len() > MAX_SEEN_KEYS {
            let mut by_age: Vec<(u64, String)> =
                seen_keys.iter().map(|(k, t)| (*t, k.clone())).collect();
            by_age.sort();
            let drop_n = seen_keys.len() - MAX_SEEN_KEYS;
            for (_, k) in by_age.into_iter().take(drop_n) {
                seen_keys.remove(&k);
            }
        }

        let seq = SIGNAL_SEQ.fetch_add(1, Ordering::Relaxed);
        let ev = SignalEvent {
            id: format!("sigev-{now_ms}-{seq}"),
            event_type: event_type.to_string(),
            event_key,
            summary,
            matched_rule_ids: matched_ids,
            dispatches: Vec::new(),
            ts_ms: now_ms,
        };
        events.push(ev.clone());
        if events.len() > 100 {
            let drop_n = events.len() - 100;
            events.drain(0..drop_n);
        }
        save_events_and_keys_unlocked(root_data_dir, &events, &seen_keys)?;
        Ok((ev, matched, false))
    })
}

pub fn emit_signal(
    root_data_dir: &Path,
    event_type_raw: &str,
    payload: &Value,
) -> Result<(SignalEvent, Vec<SignalRule>), String> {
    let (ev, matched, _) = emit_signal_with_dedup(root_data_dir, event_type_raw, payload)?;
    Ok((ev, matched))
}

fn record_event_dispatches(root_data_dir: &Path, event_id: &str, dispatches: Vec<Value>) {
    if dispatches.is_empty() {
        return;
    }
    with_signal_lock(root_data_dir, || {
        let (mut events, seen_keys) = load_events_and_keys_unlocked(root_data_dir);
        if let Some(ev) = events.iter_mut().find(|e| e.id == event_id) {
            ev.dispatches.extend(dispatches);
        }
        let _ = save_events_and_keys_unlocked(root_data_dir, &events, &seen_keys);
    });
}

fn resolve_rule_handoff_target(root_data_dir: &Path, rule: &SignalRule) -> Option<String> {
    if let Some(ref to) = rule.target_handoff_to {
        if !to.trim().is_empty() {
            return Some(to.trim().to_string());
        }
    }
    if let Some(ref wf_id) = rule.target_workflow_id {
        let workflows = crate::company_workflows::load_workflows(root_data_dir);
        let wf_low = wf_id.trim().to_ascii_lowercase();
        if let Some(wf) = workflows.iter().find(|w| {
            w.id.eq_ignore_ascii_case(wf_id)
                || w.name.eq_ignore_ascii_case(wf_id)
                || crate::slugify(&w.name) == wf_low
        }) {
            if let Some(step) = wf.steps.first() {
                if !step.owner.trim().is_empty() {
                    return Some(format!("workflow:{}#{}", wf.id, step.order.max(1)));
                }
            }
        }
    }
    None
}

fn execute_one_rule_dispatch(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    rule: &SignalRule,
    ev: &SignalEvent,
    payload: &Value,
) -> Value {
    let mut task = format!(
        "{}\n\nSignal trigger: {} ({})\nEvent key: {}\nDetail: {}",
        rule.action_prompt, ev.event_type, rule.name, ev.event_key, ev.summary
    );
    let mut attach = Vec::new();
    if let Some(f) = payload["file"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        attach.push(f.to_string());
        task.push_str(&format!("\nAttached file: {f}"));
    }
    let source_person = payload["person_id"].as_str().map(str::trim).filter(|s| !s.is_empty());

    if let Some(to_spec) = resolve_rule_handoff_target(&root_cfg.data_dir, rule) {
        let res = crate::agent_handoff::execute_signal_handoff(
            root_cfg,
            library,
            &rule.id,
            &rule.created_by,
            &to_spec,
            &task,
            &attach,
            source_person,
        );
        return match res {
            Ok(msg) => json!({
                "rule_id": rule.id,
                "kind": if rule.target_workflow_id.is_some() { "workflow_handoff" } else { "hand_off" },
                "to": to_spec,
                "ok": true,
                "result": crate::truncate(&msg, 240),
            }),
            Err(err) => json!({
                "rule_id": rule.id,
                "kind": if rule.target_workflow_id.is_some() { "workflow_handoff" } else { "hand_off" },
                "to": to_spec,
                "ok": false,
                "error": err,
            }),
        };
    }
    json!({
        "rule_id": rule.id,
        "kind": "recorded_only",
        "ok": true,
    })
}

/// Dispatch all rules matched by an emitted signal event (either inline or on a background worker).
pub fn dispatch_matched_rules(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    ev: &SignalEvent,
    matched: &[SignalRule],
    payload: &Value,
    async_exec: bool,
) -> Vec<Value> {
    if matched.is_empty() {
        return Vec::new();
    }
    let actionable: Vec<SignalRule> = matched
        .iter()
        .filter(|r| resolve_rule_handoff_target(&root_cfg.data_dir, r).is_some())
        .cloned()
        .collect();
    if actionable.is_empty() {
        return Vec::new();
    }
    if async_exec {
        let scheduled: Vec<Value> = actionable
            .iter()
            .map(|r| json!({"rule_id": r.id, "kind": "scheduled_async"}))
            .collect();
        let cfg_c = root_cfg.clone();
        let lib_c = library.clone();
        let ev_c = ev.clone();
        let payload_c = payload.clone();
        let _ = std::thread::Builder::new()
            .name(format!("ergon-sig-{}", ev.event_type))
            .stack_size(4 * 1024 * 1024)
            .spawn(move || {
                let mut dispatches = Vec::new();
                for r in &actionable {
                    dispatches.push(execute_one_rule_dispatch(
                        &cfg_c, &lib_c, r, &ev_c, &payload_c,
                    ));
                }
                record_event_dispatches(&cfg_c.data_dir, &ev_c.id, dispatches);
            });
        return scheduled;
    }
    let mut dispatches = Vec::new();
    for r in &actionable {
        dispatches.push(execute_one_rule_dispatch(
            root_cfg, library, r, ev, payload,
        ));
    }
    record_event_dispatches(&root_cfg.data_dir, &ev.id, dispatches.clone());
    dispatches
}

fn emit_and_dispatch(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    event_type: &str,
    payload: &Value,
    async_exec: bool,
) -> Option<SignalEvent> {
    let (mut ev, matched, dedup) =
        emit_signal_with_dedup(&root_cfg.data_dir, event_type, payload).ok()?;
    if dedup || matched.is_empty() {
        return None;
    }
    ev.dispatches = dispatch_matched_rules(root_cfg, library, &ev, &matched, payload, async_exec);
    Some(ev)
}

fn classify_mail_signal_kinds(subject: &str, body: &str, rules: &[SignalRule]) -> Vec<&'static str> {
    let text = format!("{} {}", subject, body).to_ascii_lowercase();
    let mut kinds = Vec::new();
    let has_rule = |kind: &str| rules.iter().any(|r| r.enabled && r.event_type == kind);

    if has_rule("invoice_received")
        && ["invoice", "inv-", "remittance", "amount due", "billing statement"]
            .iter()
            .any(|k| text.contains(k))
    {
        kinds.push("invoice_received");
    }
    if has_rule("support_spike")
        && ["support spike", "ticket spike", "support queue", "tickets", "outage", "sev1", "incident"]
            .iter()
            .any(|k| text.contains(k))
    {
        kinds.push("support_spike");
    }
    if has_rule("renewal_window")
        && ["renewal", "renew", "expiring", "auto-renew", "contract term"]
            .iter()
            .any(|k| text.contains(k))
    {
        kinds.push("renewal_window");
    }
    if has_rule("sla_breach")
        && ["sla breach", "sla", "overdue", "past due", "missed deadline"]
            .iter()
            .any(|k| text.contains(k))
    {
        kinds.push("sla_breach");
    }
    kinds
}

/// Real runtime emitter for inbound mail (Outlook inbox poll, IMAP poll, or desk inbound).
#[allow(clippy::too_many_arguments)]
pub fn emit_for_inbound_mail(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    from: &str,
    to: &str,
    subject: &str,
    body: &str,
    async_exec: bool,
) -> Vec<SignalEvent> {
    if !has_enabled_rules(&root_cfg.data_dir) {
        return Vec::new();
    }
    let rules = with_signal_lock(&root_cfg.data_dir, || load_rules_unlocked(&root_cfg.data_dir));
    let kinds = classify_mail_signal_kinds(subject, body, &rules);
    if kinds.is_empty() {
        return Vec::new();
    }
    let mail_fp = sha256_hex(
        format!(
            "{}|{}|{}|{}",
            from.trim().to_ascii_lowercase(),
            to.trim().to_ascii_lowercase(),
            subject.trim(),
            body.trim()
        )
        .as_bytes(),
    );
    let mut emitted = Vec::new();
    for kind in kinds {
        let payload = json!({
            "event_key": format!("mail:{kind}:{}", &mail_fp[..24]),
            "summary": format!("Inbound mail from {} ({}): {}", from.trim(), to.trim(), subject.trim()),
            "from": from,
            "to": to,
            "subject": subject,
            "body": crate::truncate(body, 600),
        });
        if let Some(ev) = emit_and_dispatch(root_cfg, library, kind, &payload, async_exec) {
            emitted.push(ev);
        }
    }
    emitted
}

/// Real runtime emitter for files dropped into a watched folder.
#[allow(clippy::too_many_arguments)]
pub fn emit_for_dropped_file(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    person_id: &str,
    trigger_id: &str,
    trigger_name: &str,
    trigger_file: &str,
    sha256: &str,
    async_exec: bool,
) -> Option<SignalEvent> {
    if !has_enabled_rules(&root_cfg.data_dir) {
        return None;
    }
    let has_fd_rule = with_signal_lock(&root_cfg.data_dir, || {
        load_rules_unlocked(&root_cfg.data_dir)
            .into_iter()
            .any(|r| r.enabled && r.event_type == "file_dropped")
    });
    if !has_fd_rule {
        return None;
    }
    let payload = json!({
        "event_key": format!("file_dropped:{trigger_id}:{sha256}"),
        "summary": format!("File dropped in '{trigger_name}': {trigger_file}"),
        "file": trigger_file,
        "sha256": sha256,
        "person_id": person_id,
        "trigger_id": trigger_id,
    });
    emit_and_dispatch(root_cfg, library, "file_dropped", &payload, async_exec)
}

fn ci_field<'a>(obj: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    for want in keys {
        for (k, v) in obj {
            if k.eq_ignore_ascii_case(want) {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    return Some(s);
                }
            }
        }
    }
    None
}

fn ci_num(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    for want in keys {
        for (k, v) in obj {
            if k.eq_ignore_ascii_case(want) {
                if let Some(n) = v.as_f64() {
                    return Some(n);
                }
                if let Some(s) = v.as_str() {
                    if let Ok(n) = s.trim().parse::<f64>() {
                        return Some(n);
                    }
                }
            }
        }
    }
    None
}

/// Real runtime emitter scanning imported company tables (`company/imports/*.jsonl`)
/// for overdue invoices, past-due SLA breaches, or upcoming renewals.
pub fn scan_imported_tables_for_signals(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    async_exec: bool,
) -> Vec<SignalEvent> {
    if !has_enabled_rules(&root_cfg.data_dir) {
        return Vec::new();
    }
    let rules = with_signal_lock(&root_cfg.data_dir, || load_rules_unlocked(&root_cfg.data_dir));
    let active_types: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled)
        .map(|r| r.event_type.as_str())
        .collect();
    if !active_types.contains("sla_breach")
        && !active_types.contains("renewal_window")
        && !active_types.contains("invoice_received")
    {
        return Vec::new();
    }

    let imp_dir = crate::company_db::company_dir(&root_cfg.data_dir).join("imports");
    let Ok(entries) = std::fs::read_dir(&imp_dir) else {
        return Vec::new();
    };
    let today = crate::records::date_string_local(now_millis());
    let mut emitted = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let source = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("import")
            .to_string();
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        for (row_idx, line) in BufReader::new(file).lines().map_while(Result::ok).take(5000).enumerate() {
            let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let status = ci_field(&obj, &["status", "state", "payment_status", "sla_status"])
                .unwrap_or("")
                .to_ascii_lowercase();
            let days_late = ci_num(&obj, &["days_overdue", "days_late", "overdue_days"]).unwrap_or(0.0);
            let due_date = ci_field(&obj, &["due_date", "due"]).unwrap_or("");
            let is_settled = matches!(status.as_str(), "paid" | "closed" | "settled" | "resolved");
            let is_overdue = !is_settled
                && (matches!(
                    status.as_str(),
                    "overdue" | "past due" | "past_due" | "delinquent" | "breach" | "sla_breach"
                ) || days_late > 0.0
                    || (!due_date.is_empty() && due_date.len() >= 10 && due_date < today.as_str()));
            let is_renewal = status.contains("renewal") || status.contains("expiring");

            let row_id = ci_field(&obj, &["invoice_id", "invoice", "id", "order_id", "ticket_id", "key"])
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("row{row_idx}-{}", &sha256_hex(line.as_bytes())[..12]));
            let customer = ci_field(&obj, &["customer", "client", "vendor", "account"]).unwrap_or("");
            let amount = ci_field(&obj, &["amount", "total", "total_usd"]).unwrap_or("");

            if is_overdue && active_types.contains("sla_breach") {
                let payload = json!({
                    "event_key": format!("import:{source}:sla_breach:{row_id}"),
                    "summary": format!("Overdue row in imported '{source}': {row_id} ({customer} {amount}, status={status}, days_overdue={days_late})"),
                    "source": source,
                    "row_id": row_id,
                    "row": Value::Object(obj.clone()),
                });
                if let Some(ev) = emit_and_dispatch(root_cfg, library, "sla_breach", &payload, async_exec) {
                    emitted.push(ev);
                }
            }
            if is_renewal && active_types.contains("renewal_window") {
                let payload = json!({
                    "event_key": format!("import:{source}:renewal_window:{row_id}"),
                    "summary": format!("Renewal window row in imported '{source}': {row_id} ({customer}, status={status})"),
                    "source": source,
                    "row_id": row_id,
                    "row": Value::Object(obj),
                });
                if let Some(ev) = emit_and_dispatch(root_cfg, library, "renewal_window", &payload, async_exec) {
                    emitted.push(ev);
                }
            }
        }
    }
    emitted
}

/// Real runtime emitter when an employee approves a pending decision card.
pub fn emit_for_approval(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    person_id: &str,
    decision: &Value,
    async_exec: bool,
) -> Option<SignalEvent> {
    if decision["status"].as_str() != Some("approved") {
        return None;
    }
    if !has_enabled_rules(&root_cfg.data_dir) {
        return None;
    }
    let has_wf_rule = with_signal_lock(&root_cfg.data_dir, || {
        load_rules_unlocked(&root_cfg.data_dir)
            .into_iter()
            .any(|r| r.enabled && r.event_type == "workflow_step_done")
    });
    if !has_wf_rule {
        return None;
    }
    let did = decision["id"].as_str().unwrap_or("");
    let kind = decision["kind"].as_str().unwrap_or("decision");
    let summary_txt = decision["summary"].as_str().unwrap_or("");
    let payload = json!({
        "event_key": format!("approval:{did}"),
        "summary": format!("Approval granted by {person_id} ({kind}): {summary_txt}"),
        "decision_id": did,
        "decision_kind": kind,
        "approved": true,
        "person_id": person_id,
    });
    emit_and_dispatch(root_cfg, library, "workflow_step_done", &payload, async_exec)
}

/// Real runtime emitter when a workflow step or pipeline step finishes.
#[allow(clippy::too_many_arguments)]
pub fn emit_for_workflow_step_done(
    root_cfg: &Config,
    library: &Arc<Mutex<Library>>,
    workflow_id: &str,
    step_id: &str,
    run_id: &str,
    actor_id: &str,
    step_summary: &str,
    async_exec: bool,
) -> Option<SignalEvent> {
    if !has_enabled_rules(&root_cfg.data_dir) {
        return None;
    }
    let has_wf_rule = with_signal_lock(&root_cfg.data_dir, || {
        load_rules_unlocked(&root_cfg.data_dir)
            .into_iter()
            .any(|r| r.enabled && r.event_type == "workflow_step_done")
    });
    if !has_wf_rule {
        return None;
    }
    let payload = json!({
        "event_key": format!("wfstep:{workflow_id}:{step_id}:{run_id}"),
        "summary": format!("Workflow step '{workflow_id}#{step_id}' completed by {actor_id}: {}", crate::truncate(step_summary, 140)),
        "workflow_id": workflow_id,
        "step_id": step_id,
        "run_id": run_id,
        "actor_id": actor_id,
    });
    emit_and_dispatch(root_cfg, library, "workflow_step_done", &payload, async_exec)
}
