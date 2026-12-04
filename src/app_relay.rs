//! Generic Hosted / Companion App sub-agent turn and deduplicated click-off relay.
//!
//! Keeps a bounded ring buffer (`MAX_RELAY_SESSIONS`) of relayed `session_id`s
//! at `<person_data_dir>/app_relays.json` (`0600` atomic write) so overlapping
//! browser close / blur / pagehide events never double-relay into the Main
//! Teammate thread, internal session board, or Hindsight `experience` memory.

use crate::library::LibraryItem;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::{hindsight_memory, llm, logging, session_manager, Config, Store};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MAX_RELAY_SESSIONS: usize = 200;
const MAX_AGENT_MESSAGE_BYTES: usize = 8192;
static APP_RELAY_LOCK: Mutex<()> = Mutex::new(());

pub fn app_relays_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("app_relays.json")
}

fn load_relayed_ids_unlocked(person_data_dir: &Path) -> Vec<String> {
    let path = app_relays_path(person_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["relayed_session_ids"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn save_relayed_ids_unlocked(person_data_dir: &Path, ids: &[String]) -> Result<(), String> {
    let payload = json!({
        "relayed_session_ids": ids,
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize app_relays: {e}"))?;
    atomic_write_bytes_with_mode(&app_relays_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save app_relays: {e}"))
}

fn sanitize_reply(raw: &str) -> String {
    logging::redact_secrets(raw)
        .replace("Rune", "workflow")
        .trim()
        .to_string()
}

fn describe_action(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        let t = s.trim();
        if !t.is_empty() {
            return truncate(t, 80);
        }
    }
    let kind = v["type"]
        .as_str()
        .or_else(|| v["action"].as_str())
        .map(str::trim)
        .unwrap_or("");
    let detail = v["summary"]
        .as_str()
        .or_else(|| v["title"].as_str())
        .or_else(|| v["description"].as_str())
        .or_else(|| v["customer"].as_str())
        .or_else(|| v["label"].as_str())
        .map(str::trim)
        .unwrap_or("");
    match (kind.is_empty(), detail.is_empty()) {
        (false, false) => truncate(&format!("{kind}: {detail}"), 90),
        (false, true) => truncate(kind, 60),
        (true, false) => truncate(detail, 80),
        (true, true) => "update".to_string(),
    }
}

fn build_relay_summary(app_name: &str, actions: &[Value], raw_summary: Option<&str>) -> String {
    let explicit = raw_summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| sanitize_reply(&truncate(s, 400)));
    if let Some(clean) = explicit.filter(|s| !s.is_empty()) {
        return clean;
    }
    let previews: Vec<String> = actions.iter().take(3).map(describe_action).collect();
    let base = if previews.is_empty() {
        format!("Completed {} update(s) in {app_name}.", actions.len())
    } else if actions.len() > 3 {
        format!("{}; +{} more", previews.join("; "), actions.len() - 3)
    } else {
        previews.join("; ")
    };
    sanitize_reply(&truncate(&base, 400))
}

fn local_fast_reply(app: &LibraryItem, message: &str, context: &Value) -> Value {
    let clean_msg = sanitize_reply(&truncate(message, 160));
    let ctx_note = match context.as_object() {
        Some(map) if !map.is_empty() => format!(" with {} context field(s)", map.len()),
        _ => String::new(),
    };
    json!({
        "reply": format!(
            "{} agent ready{}: noted \"{}\".",
            app.name, ctx_note, clean_msg
        ),
        "actions": [],
    })
}

/// Execute a speed-tuned, app-scoped sub-agent turn for `POST /api/apps/{id}/agent-message`.
pub fn run_app_agent_message(
    cfg: &Config,
    app: &LibraryItem,
    body: &Value,
) -> Result<Value, (u16, String)> {
    let started = Instant::now();
    if !body.is_object() {
        return Err((400, "JSON object body is required".to_string()));
    }
    let raw_message = body["message"].as_str().unwrap_or("");
    let message = raw_message.trim();
    if message.is_empty() {
        return Err((400, "message is required".to_string()));
    }
    if message.len() > MAX_AGENT_MESSAGE_BYTES {
        return Err((400, "message exceeds 8KB limit".to_string()));
    }
    let context = body.get("context").cloned().unwrap_or_else(|| json!({}));

    if !cfg.model_configured() {
        let fast = local_fast_reply(app, message, &context);
        let latency_ms = started.elapsed().as_millis() as u64;
        return Ok(json!({
            "ok": true,
            "mode": "local_fast",
            "app_id": app.id,
            "reply": fast["reply"],
            "actions": fast["actions"],
            "latency_ms": latency_ms,
        }));
    }

    let tools_line = if app.agent_tools_url.trim().is_empty() {
        "none".to_string()
    } else {
        app.agent_tools_url.trim().to_string()
    };
    let ctx_str = truncate(&context.to_string(), 2000);
    let system_prompt = format!(
        "You are the focused fast assistant embedded inside the company app \"{}\" (id: {}).\n\
         App purpose: {}\n\
         App tools endpoint: {}\n\
         Current app context JSON: {}\n\n\
         Stay strictly scoped to this app and respond ONLY with a single JSON object:\n\
         {{\"say\": \"<concise plain-English reply>\", \"actions\": [<optional structured action objects>]}}",
        app.name, app.id, app.description, tools_line, ctx_str
    );
    let messages = vec![
        json!({ "role": "system", "content": system_prompt }),
        json!({ "role": "user", "content": message }),
    ];

    match llm::call_model(cfg, &format!("app-agent:{}", app.id), &messages) {
        Ok(model_val) => {
            let reply_raw = model_val["reply"]
                .as_str()
                .or_else(|| model_val["say"].as_str())
                .or_else(|| model_val["done"].as_str())
                .or_else(|| model_val["summary"].as_str())
                .unwrap_or("Completed request.");
            let reply = sanitize_reply(reply_raw);
            let actions = model_val["actions"].as_array().cloned().unwrap_or_default();
            let latency_ms = started.elapsed().as_millis() as u64;
            Ok(json!({
                "ok": true,
                "mode": "model",
                "app_id": app.id,
                "reply": reply,
                "actions": actions,
                "latency_ms": latency_ms,
            }))
        }
        Err(_) => {
            let fast = local_fast_reply(app, message, &context);
            let latency_ms = started.elapsed().as_millis() as u64;
            Ok(json!({
                "ok": true,
                "mode": "local_fast",
                "app_id": app.id,
                "reply": fast["reply"],
                "actions": fast["actions"],
                "latency_ms": latency_ms,
            }))
        }
    }
}

/// Deduplicated click-off relay for `POST /api/apps/{id}/relay`.
pub fn relay_app_session(
    person_data_dir: &Path,
    store: &Arc<Mutex<Store>>,
    app: &LibraryItem,
    body: &Value,
) -> Result<Value, (u16, String)> {
    if !body.is_object() {
        return Err((400, "JSON object body is required".to_string()));
    }
    let session_id = body["session_id"].as_str().unwrap_or("").trim();
    if session_id.is_empty() {
        return Err((400, "session_id is required".to_string()));
    }
    if session_id.len() > 128 {
        return Err((400, "session_id is too long".to_string()));
    }
    let Some(actions) = body["actions"].as_array() else {
        return Err((400, "actions array is required".to_string()));
    };
    if actions.is_empty() {
        return Ok(json!({
            "ok": true,
            "relayed": false,
            "reason": "empty",
        }));
    }

    {
        let _guard = APP_RELAY_LOCK.lock().unwrap_or_else(|p| p.into_inner());
        let mut ids = load_relayed_ids_unlocked(person_data_dir);
        if ids.iter().any(|existing| existing == session_id) {
            return Ok(json!({
                "ok": true,
                "relayed": false,
                "duplicate": true,
            }));
        }
        ids.push(session_id.to_string());
        if ids.len() > MAX_RELAY_SESSIONS {
            let drop_n = ids.len() - MAX_RELAY_SESSIONS;
            ids.drain(..drop_n);
        }
        save_relayed_ids_unlocked(person_data_dir, &ids).map_err(|e| (500, e))?;
    }

    let action_count = actions.len();
    let summary = build_relay_summary(&app.name, actions, body["summary"].as_str());
    let plural = if action_count == 1 { "" } else { "s" };
    let main_msg = format!(
        "{} relay ({} action{}): {}",
        app.name, action_count, plural, summary
    );
    let board_msg = format!(
        "{} ({} action{}): {}",
        app.name, action_count, plural, summary
    );
    let hindsight_msg = format!(
        "Via {} ({} action{}): {}",
        app.name, action_count, plural, summary
    );

    {
        let mut s = store.lock().unwrap_or_else(|p| p.into_inner());
        s.ensure_main_session();
        s.push("main", "assistant", &main_msg);
    }

    let _ = session_manager::post_board_message(
        person_data_dir,
        &format!("app-agent:{}", app.id),
        "main",
        None,
        "relay",
        &board_msg,
    );

    let _ = hindsight_memory::memory_retain(
        person_data_dir,
        &json!({
            "kind": "experience",
            "content": hindsight_msg,
            "entities": [app.id, app.name],
            "source_session_id": format!("app-agent:{}", app.id),
            "confidence": 0.9,
        }),
    );

    Ok(json!({
        "ok": true,
        "relayed": true,
        "session_id": session_id,
        "action_count": action_count,
    }))
}
