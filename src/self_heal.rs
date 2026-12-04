//! Self-Healing Integration & Plain-English Resilience Layer (`self_heal.rs`).
//!
//! Classifies connector and MCP errors into plain-English diagnostics without
//! leaking tokens, stack traces, or host paths; performs bounded automatic
//! recovery (OAuth refresh, backoff retry, stdio restart); records a 100-event
//! `0600` ring buffer in `<person_data_dir>/self_heal_log.json`; and can file
//! sanitized support tickets on unrecoverable failures.

use crate::harness_memory::contains_secret_pattern;
use crate::records::now_millis;
use crate::playbooks::contains_host_path;
use crate::tools::atomic_write_bytes_with_mode;
use crate::Config;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

pub const SELF_HEAL_LOG_CAP: usize = 100;

static SELF_HEAL_LOCK: Mutex<()> = Mutex::new(());
static HEAL_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn self_heal_log_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("self_heal_log.json")
}

fn with_heal_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = SELF_HEAL_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

#[derive(Clone, Debug, PartialEq)]
pub struct ErrorClassification {
    pub category: String,
    pub recoverable: bool,
    pub plain_english: String,
    pub recommended_action: String,
}

impl ErrorClassification {
    pub fn to_json(&self) -> Value {
        json!({
            "category": self.category,
            "recoverable": self.recoverable,
            "plain_english": self.plain_english,
            "recommended_action": self.recommended_action,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SelfHealEvent {
    pub id: String,
    pub ts_ms: u64,
    pub integration: String,
    pub kind: String,
    pub category: String,
    pub recoverable: bool,
    pub outcome: String,
    pub attempts: u32,
    pub plain_english: String,
    pub recommended_action: String,
    pub ticket_id: Option<String>,
    pub sanitized_detail: String,
}

impl SelfHealEvent {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "ts_ms": self.ts_ms,
            "integration": self.integration,
            "kind": self.kind,
            "category": self.category,
            "recoverable": self.recoverable,
            "outcome": self.outcome,
            "attempts": self.attempts,
            "plain_english": self.plain_english,
            "recommended_action": self.recommended_action,
            "ticket_id": self.ticket_id,
            "sanitized_detail": self.sanitized_detail,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let integration = v["integration"].as_str()?.trim().to_string();
        if id.is_empty() || integration.is_empty() {
            return None;
        }
        Some(Self {
            id,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            integration,
            kind: v["kind"].as_str().unwrap_or("integration").to_string(),
            category: v["category"].as_str().unwrap_or("unknown").to_string(),
            recoverable: v["recoverable"].as_bool().unwrap_or(false),
            outcome: v["outcome"].as_str().unwrap_or("failed").to_string(),
            attempts: v["attempts"].as_u64().unwrap_or(1) as u32,
            plain_english: v["plain_english"].as_str().unwrap_or("").to_string(),
            recommended_action: v["recommended_action"].as_str().unwrap_or("").to_string(),
            ticket_id: v["ticket_id"].as_str().map(str::to_string),
            sanitized_detail: v["sanitized_detail"].as_str().unwrap_or("").to_string(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct SelfHealOutcome {
    pub classification: ErrorClassification,
    pub event: SelfHealEvent,
    pub recovered: bool,
    pub ticket_id: Option<String>,
}

impl SelfHealOutcome {
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "recovered": self.recovered,
            "ticket_id": self.ticket_id,
            "classification": self.classification.to_json(),
            "event": self.event.to_json(),
        })
    }
}

pub fn sanitize_integration_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || contains_secret_pattern(trimmed) || contains_host_path(trimmed) {
        return "app integration".to_string();
    }
    let scrubbed = crate::contracts::scrub_user_text(&crate::redact_host_paths(trimmed));
    let clean: String = scrubbed
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        .collect();
    let compact = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        "app integration".to_string()
    } else {
        crate::tools::truncate(&compact, 64)
    }
}

pub fn sanitize_error_detail(raw_err: &str) -> String {
    let mut kept_lines = Vec::new();
    for line in raw_err.lines() {
        let low = line.to_ascii_lowercase();
        if low.contains("stack backtrace")
            || low.contains("panicked at")
            || low.trim_start().starts_with("at ")
            || low.contains("note: run with `rust_backtrace")
            || (low.contains(".rs:") && (low.contains("0:") || low.contains("1:") || low.contains("   at")))
        {
            continue;
        }
        kept_lines.push(line.trim());
    }
    let joined = kept_lines.join(" ");
    let mut safe = crate::tripwire::redact(&joined);
    safe = crate::redact_host_paths(&safe);
    safe = crate::contracts::scrub_user_text(&safe);
    safe = redact_inline_secret_tokens(&safe);
    if contains_secret_pattern(&safe) || contains_host_path(&safe) {
        return "[redacted technical error detail]".to_string();
    }
    let compact = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() {
        "Integration request did not complete.".to_string()
    } else {
        crate::tools::truncate(&compact, 180)
    }
}

fn redact_inline_secret_tokens(input: &str) -> String {
    let mut out_words = Vec::new();
    for word in input.split_whitespace() {
        let low = word.to_ascii_lowercase();
        if contains_secret_pattern(word)
            || low.starts_with("bearer")
            || low.starts_with("token=")
            || low.starts_with("api_key=")
            || low.starts_with("apikey=")
            || low.starts_with("secret=")
            || low.starts_with("password=")
            || low.starts_with("passwd=")
        {
            out_words.push("[REDACTED]".to_string());
        } else {
            out_words.push(word.to_string());
        }
    }
    out_words.join(" ")
}

/// Classify a raw integration or MCP error into plain-English resilience metadata.
///
/// Never echoes raw stack traces, secret tokens, or local host filesystem paths.
pub fn classify_integration_error(integration: &str, raw_err: &str) -> ErrorClassification {
    let safe_name = sanitize_integration_name(integration);
    let low = raw_err.to_ascii_lowercase();

    // 1. Permission / policy / configuration errors (require human/admin action).
    if low.contains("403")
        || low.contains("forbidden")
        || low.contains("permission denied")
        || low.contains("insufficient_scope")
        || low.contains("egress guard")
        || low.contains("air-gapped")
        || low.contains("air_gapped")
        || low.contains("unknown connector")
        || low.contains("unknown mcp server")
        || low.contains("missing oauth2 refresh")
        || low.contains("invalid config")
        || low.contains("unsupported mcp transport")
        || (low.contains("disabled") && (low.contains("connector") || low.contains("mcp") || low.contains("policy")))
    {
        return ErrorClassification {
            category: "permission_config".to_string(),
            recoverable: false,
            plain_english: format!(
                "{safe_name} cannot run with its current permissions or workspace settings."
            ),
            recommended_action: "Review app permissions in Settings or ask your admin to check workspace access rules.".to_string(),
        };
    }

    // 2. OAuth 401 / expired session token.
    if low.contains("401")
        || low.contains("unauthorized")
        || low.contains("invalid_token")
        || low.contains("invalid_grant")
        || low.contains("token expired")
        || low.contains("expired token")
        || (low.contains("oauth") && (low.contains("expired") || low.contains("revoked")))
    {
        return ErrorClassification {
            category: "oauth_expired".to_string(),
            recoverable: true,
            plain_english: format!(
                "{safe_name} needs a fresh sign-in token because the previous session expired."
            ),
            recommended_action: "Refreshing your connection token automatically; reconnect in Settings if it still fails.".to_string(),
        };
    }

    // 3. Rate limiting (429).
    if low.contains("429")
        || low.contains("too many requests")
        || low.contains("rate limit")
        || low.contains("rate-limit")
        || low.contains("rate_limit")
        || low.contains("throttl")
        || low.contains("quota exceeded")
    {
        return ErrorClassification {
            category: "rate_limit".to_string(),
            recoverable: true,
            plain_english: format!(
                "{safe_name} is temporarily busy due to rate limits."
            ),
            recommended_action: "Waiting briefly and retrying automatically.".to_string(),
        };
    }

    // 4. Local stdio tool / MCP process crash.
    if low.contains("stdio")
        || low.contains("crashed")
        || low.contains("exit status")
        || low.contains("exited")
        || low.contains("sigterm")
        || low.contains("sigkill")
        || low.contains("sigsegv")
        || low.contains("failed to spawn")
        || low.contains("child process")
        || low.contains("closed unexpectedly")
        || low.contains("eof from mcp")
    {
        return ErrorClassification {
            category: "mcp_crash".to_string(),
            recoverable: true,
            plain_english: format!(
                "The background helper for {safe_name} stopped unexpectedly."
            ),
            recommended_action: "Restarting the helper connection automatically; file a support note if it keeps stopping.".to_string(),
        };
    }

    // 5. Transient network / timeout / connection reset / 5xx.
    if low.contains("timed out")
        || low.contains("timeout")
        || low.contains("connection reset")
        || low.contains("connection refused")
        || low.contains("broken pipe")
        || low.contains("unexpected eof")
        || low.contains("econnreset")
        || low.contains("etimedout")
        || low.contains("502")
        || low.contains("503")
        || low.contains("504")
        || low.contains("dns")
        || low.contains("connect failed")
        || low.contains("network")
    {
        return ErrorClassification {
            category: "transient_network".to_string(),
            recoverable: true,
            plain_english: format!(
                "{safe_name} hit a temporary connection interruption."
            ),
            recommended_action: "Retrying the connection automatically in a moment.".to_string(),
        };
    }

    // 6. Unclassified fallback.
    ErrorClassification {
        category: "unknown".to_string(),
        recoverable: false,
        plain_english: format!(
            "{safe_name} encountered an unexpected error and needs attention."
        ),
        recommended_action: "Check the integration settings or send a diagnostics note to IT support.".to_string(),
    }
}

fn load_events_unlocked(person_data_dir: &Path) -> Vec<SelfHealEvent> {
    let Ok(raw) = std::fs::read_to_string(self_heal_log_path(person_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    let arr = v["events"]
        .as_array()
        .or_else(|| v.as_array())
        .cloned()
        .unwrap_or_default();
    arr.iter().filter_map(SelfHealEvent::from_json).collect()
}

fn save_events_unlocked(person_data_dir: &Path, events: &[SelfHealEvent]) -> Result<(), String> {
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let payload = json!({
        "version": 1,
        "events": events.iter().map(SelfHealEvent::to_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize self_heal_log.json: {e}"))?;
    atomic_write_bytes_with_mode(&self_heal_log_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write self_heal_log.json: {e}"))
}

pub fn load_heal_events(person_data_dir: &Path) -> Vec<SelfHealEvent> {
    with_heal_lock(|| load_events_unlocked(person_data_dir))
}

pub fn record_heal_event(
    person_data_dir: &Path,
    integration: &str,
    kind: &str,
    raw_err: &str,
    outcome: &str,
    attempts: u32,
    ticket_id: Option<&str>,
) -> Result<SelfHealEvent, String> {
    let classification = classify_integration_error(integration, raw_err);
    let safe_name = sanitize_integration_name(integration);
    let now_ms = now_millis();
    let seq = HEAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let event = SelfHealEvent {
        id: format!("heal-{now_ms}-{seq}"),
        ts_ms: now_ms,
        integration: safe_name,
        kind: match kind.trim().to_ascii_lowercase().as_str() {
            "mcp" => "mcp".to_string(),
            "connector" => "connector".to_string(),
            _ => "integration".to_string(),
        },
        category: classification.category,
        recoverable: classification.recoverable,
        outcome: outcome.trim().to_string(),
        attempts: attempts.max(1),
        plain_english: classification.plain_english,
        recommended_action: classification.recommended_action,
        ticket_id: ticket_id.map(str::to_string),
        sanitized_detail: sanitize_error_detail(raw_err),
    };

    with_heal_lock(|| {
        let mut events = load_events_unlocked(person_data_dir);
        events.push(event.clone());
        if events.len() > SELF_HEAL_LOG_CAP {
            let drop_n = events.len() - SELF_HEAL_LOG_CAP;
            events.drain(0..drop_n);
        }
        save_events_unlocked(person_data_dir, &events)?;
        Ok(event)
    })
}

pub fn self_heal_status_json(person_data_dir: &Path) -> Value {
    let now_ms = now_millis();
    let day_ago = now_ms.saturating_sub(86_400_000);
    let events = load_heal_events(person_data_dir);

    let auto_recovered_24h = events
        .iter()
        .filter(|e| e.ts_ms >= day_ago && e.outcome == "recovered")
        .count();

    let mut latest_by_integration: HashMap<String, &SelfHealEvent> = HashMap::new();
    for ev in &events {
        latest_by_integration.insert(ev.integration.to_ascii_lowercase(), ev);
    }
    let needs_attention = latest_by_integration
        .values()
        .filter(|ev| ev.outcome != "recovered")
        .count();

    let mut newest_first: Vec<Value> = events.iter().rev().map(SelfHealEvent::to_json).collect();
    newest_first.truncate(50);

    json!({
        "ok": true,
        "healthy": needs_attention == 0,
        "auto_recovered_24h": auto_recovered_24h,
        "needs_attention": needs_attention,
        "events": newest_first,
    })
}

fn maybe_file_heal_ticket(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person: Option<&crate::Person>,
    integration: &str,
    classification: &ErrorClassification,
    raw_err: &str,
) -> Option<String> {
    let pid = person.map(|p| p.id.as_str()).unwrap_or("employee");
    let pname = person.map(|p| p.name.as_str()).unwrap_or("Employee");
    let ticket_cat = match classification.category.as_str() {
        "permission_config" => "permission",
        "transient_network" | "rate_limit" => "network",
        _ => "software",
    };
    let safe_name = sanitize_integration_name(integration);
    let safe_detail = sanitize_error_detail(raw_err);
    let args = json!({
        "title": format!("Integration issue: {safe_name}"),
        "description": format!("{} {}", classification.plain_english, classification.recommended_action),
        "category": ticket_cat,
        "severity": if classification.recoverable { "normal" } else { "high" },
        "filed_by": "agent",
        "include_diagnostics": true,
        "recent_failure": safe_detail,
    });
    crate::support_tickets::create_ticket(root_data_dir, person_data_dir, pid, pname, &args)
        .ok()
        .map(|(t, _)| t.id)
}

pub fn attempt_mcp_self_heal(
    root_data_dir: &Path,
    cfg: &Config,
    person: Option<&crate::Person>,
    server_id: &str,
    raw_err: &str,
    create_ticket_on_fail: bool,
) -> SelfHealOutcome {
    let classification = classify_integration_error(server_id, raw_err);
    let mut recovered = false;
    let mut attempts = 1u32;

    if classification.recoverable {
        if classification.category == "rate_limit" {
            std::thread::sleep(Duration::from_millis(100));
        }
        attempts = 2;
        if crate::mcp::discover_mcp_server(cfg, server_id).is_ok() {
            recovered = true;
        }
    }

    let ticket_id = if !recovered && create_ticket_on_fail {
        maybe_file_heal_ticket(
            root_data_dir,
            &cfg.data_dir,
            person,
            server_id,
            &classification,
            raw_err,
        )
    } else {
        None
    };

    let outcome = if recovered {
        "recovered"
    } else if ticket_id.is_some() {
        "ticket_filed"
    } else {
        "failed"
    };

    let event = record_heal_event(
        &cfg.data_dir,
        server_id,
        "mcp",
        raw_err,
        outcome,
        attempts,
        ticket_id.as_deref(),
    )
    .unwrap_or_else(|_| SelfHealEvent {
        id: format!("heal-{}", now_millis()),
        ts_ms: now_millis(),
        integration: sanitize_integration_name(server_id),
        kind: "mcp".to_string(),
        category: classification.category.clone(),
        recoverable: classification.recoverable,
        outcome: outcome.to_string(),
        attempts,
        plain_english: classification.plain_english.clone(),
        recommended_action: classification.recommended_action.clone(),
        ticket_id: ticket_id.clone(),
        sanitized_detail: sanitize_error_detail(raw_err),
    });

    SelfHealOutcome {
        classification,
        event,
        recovered,
        ticket_id,
    }
}

pub fn attempt_connector_self_heal(
    root_data_dir: &Path,
    cfg: &Config,
    person: Option<&crate::Person>,
    connector_id: &str,
    raw_err: &str,
    create_ticket_on_fail: bool,
) -> SelfHealOutcome {
    let classification = classify_integration_error(connector_id, raw_err);
    let mut recovered = false;
    let mut attempts = 1u32;

    if classification.category == "oauth_expired" {
        attempts = 2;
        if let Ok(Some(_)) = crate::connectors::force_refresh_oauth_token(&cfg.data_dir, connector_id) {
            recovered = true;
        }
    } else if classification.recoverable {
        if classification.category == "rate_limit" {
            std::thread::sleep(Duration::from_millis(100));
        }
        attempts = 2;
    }

    let ticket_id = if !recovered && create_ticket_on_fail {
        maybe_file_heal_ticket(
            root_data_dir,
            &cfg.data_dir,
            person,
            connector_id,
            &classification,
            raw_err,
        )
    } else {
        None
    };

    let outcome = if recovered {
        "recovered"
    } else if ticket_id.is_some() {
        "ticket_filed"
    } else {
        "failed"
    };

    let event = record_heal_event(
        &cfg.data_dir,
        connector_id,
        "connector",
        raw_err,
        outcome,
        attempts,
        ticket_id.as_deref(),
    )
    .unwrap_or_else(|_| SelfHealEvent {
        id: format!("heal-{}", now_millis()),
        ts_ms: now_millis(),
        integration: sanitize_integration_name(connector_id),
        kind: "connector".to_string(),
        category: classification.category.clone(),
        recoverable: classification.recoverable,
        outcome: outcome.to_string(),
        attempts,
        plain_english: classification.plain_english.clone(),
        recommended_action: classification.recommended_action.clone(),
        ticket_id: ticket_id.clone(),
        sanitized_detail: sanitize_error_detail(raw_err),
    });

    SelfHealOutcome {
        classification,
        event,
        recovered,
        ticket_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_maps_errors_without_leaking_secrets_traces_or_paths() {
        let leak_token = ["sk-", "live-SECRETTOKENVALUE999"].concat();
        let leak_path = ["/home", "/alice/secret/file.rs:42"].concat();
        let raw = format!(
            "HTTP 401 Unauthorized with token={leak_token} at {leak_path}\nstack backtrace:\n  0: foo::bar"
        );
        let c = classify_integration_error("slack", &raw);
        assert_eq!(c.category, "oauth_expired");
        assert!(c.recoverable);
        assert!(!c.plain_english.contains("SECRETTOKENVALUE"));
        assert!(!c.plain_english.contains("alice"));
        assert!(!c.plain_english.contains("stack backtrace"));

        let detail = sanitize_error_detail(&raw);
        assert!(!detail.contains("SECRETTOKENVALUE"));
        assert!(!detail.contains("alice"));
        assert!(!detail.contains("stack backtrace"));

        assert_eq!(
            classify_integration_error("hubspot", "HTTP 429 too many requests").category,
            "rate_limit"
        );
        assert_eq!(
            classify_integration_error("github", "connection reset by peer (timed out)").category,
            "transient_network"
        );
        assert_eq!(
            classify_integration_error("stdio-tool", "stdio MCP child process exited unexpectedly").category,
            "mcp_crash"
        );
        let perm = classify_integration_error("erp", "HTTP 403 forbidden: permission denied");
        assert_eq!(perm.category, "permission_config");
        assert!(!perm.recoverable);
    }

    #[test]
    fn self_heal_log_caps_at_100_events_with_0600_perms() {
        let dir = std::env::temp_dir().join(format!("ergon-heal-cap-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        for i in 0..115 {
            record_heal_event(
                &dir,
                &format!("app-{i}"),
                "connector",
                "HTTP 429 rate limit",
                "recovered",
                2,
                None,
            )
            .unwrap();
        }
        let events = load_heal_events(&dir);
        assert_eq!(events.len(), 100);
        assert_eq!(events.first().unwrap().integration, "app-15");
        assert_eq!(events.last().unwrap().integration, "app-114");

        let status = self_heal_status_json(&dir);
        assert_eq!(status["ok"], true);
        assert_eq!(status["healthy"], true);
        assert_eq!(status["auto_recovered_24h"], 100);
        assert_eq!(status["needs_attention"], 0);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(self_heal_log_path(&dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
