//! Inline A2UI card persistence, validation, and auto-emission helpers.
//!
//! Stores per-person cards (`<person_data_dir>/ui_cards.json`, mode `0600`)
//! strictly validated through `crate::contracts::UiCard::from_json` (zero raw
//! HTML/script payloads) and builds contextual `PermissionGateCard`,
//! `SetupWizardCard`, and `SupportTicketCard` instances for live runs.

use crate::contracts::{scrub_user_text, UiCard, UiChoice, WizardField};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::{plugin_cloud, plugins, truncate, Config};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_CARDS: usize = 500;
static NEXT_CARD_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn ui_cards_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("ui_cards.json")
}

pub fn next_card_id(prefix: &str) -> String {
    let clean = crate::slugify(prefix);
    let pfx = if clean.is_empty() { "card" } else { clean.as_str() };
    let seq = NEXT_CARD_SEQ.fetch_add(1, Ordering::SeqCst);
    format!("{pfx}-{}-{seq}", now_millis())
}

#[derive(Clone, Debug)]
pub struct StoredUiCard {
    pub thread_id: String,
    pub message_id: String,
    pub updated_ms: u64,
    pub card: UiCard,
}

impl StoredUiCard {
    pub fn to_json(&self) -> Value {
        json!({
            "thread_id": self.thread_id,
            "message_id": self.message_id,
            "updated_ms": self.updated_ms,
            "card": self.card.to_json(),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let card = UiCard::from_json(&v["card"]).ok()?;
        Some(Self {
            thread_id: v["thread_id"].as_str().unwrap_or("").to_string(),
            message_id: v["message_id"].as_str().unwrap_or("").to_string(),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
            card,
        })
    }
}

fn load_unlocked(person_data_dir: &Path) -> Vec<StoredUiCard> {
    let path = ui_cards_path(person_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["cards"]
        .as_array()
        .map(|arr| arr.iter().filter_map(StoredUiCard::from_json).collect())
        .unwrap_or_default()
}

fn save_unlocked(person_data_dir: &Path, items: &[StoredUiCard]) -> Result<(), String> {
    let payload = json!({
        "cards": items.iter().map(StoredUiCard::to_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize ui_cards: {e}"))?;
    atomic_write_bytes_with_mode(&ui_cards_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save ui_cards: {e}"))
}

pub fn upsert_card(
    person_data_dir: &Path,
    thread_id: &str,
    message_id: &str,
    card: &UiCard,
) -> Result<StoredUiCard, String> {
    let now = now_millis();
    lock_file!(ui_cards_path(person_data_dir));
    let mut items = load_unlocked(person_data_dir);
    let entry = StoredUiCard {
        thread_id: thread_id.to_string(),
        message_id: message_id.to_string(),
        updated_ms: now,
        card: card.clone(),
    };
    if let Some(existing) = items.iter_mut().find(|it| it.card.id() == card.id()) {
        if !thread_id.is_empty() {
            existing.thread_id = thread_id.to_string();
        }
        if !message_id.is_empty() {
            existing.message_id = message_id.to_string();
        }
        existing.updated_ms = now;
        existing.card = card.clone();
        let out = existing.clone();
        save_unlocked(person_data_dir, &items)?;
        return Ok(out);
    }
    items.push(entry.clone());
    if items.len() > MAX_CARDS {
        let drop_n = items.len() - MAX_CARDS;
        items.drain(..drop_n);
    }
    save_unlocked(person_data_dir, &items)?;
    Ok(entry)
}

/// After a sign-in, the cards that asked for it say so.
pub fn mark_signed_in(person_data_dir: &Path, provider: &str) {
    lock_file!(ui_cards_path(person_data_dir));
    let mut items = load_unlocked(person_data_dir);
    let mut changed = false;
    for item in &mut items {
        if let UiCard::SetupWizardCard { plugin_id, status, .. } = &mut item.card {
            if status != "connected" && plugin_cloud::provider_for_plugin(plugin_id) == Some(provider) {
                *status = "connected".to_string();
                changed = true;
            }
        }
    }
    if changed {
        let _ = save_unlocked(person_data_dir, &items);
    }
}

pub fn get_card(person_data_dir: &Path, card_id: &str) -> Option<StoredUiCard> {
    lock_file!(ui_cards_path(person_data_dir));
    load_unlocked(person_data_dir)
        .into_iter()
        .find(|c| c.card.id() == card_id)
}

pub fn list_cards_for_thread(person_data_dir: &Path, thread_id: &str) -> Vec<StoredUiCard> {
    lock_file!(ui_cards_path(person_data_dir));
    load_unlocked(person_data_dir)
        .into_iter()
        .filter(|c| c.thread_id == thread_id)
        .collect()
}

/// Validate and persist a card from `emit_ui_card` tool arguments.
pub fn validate_and_emit_from_args(
    person_data_dir: &Path,
    thread_id: &str,
    args: &Value,
) -> Result<UiCard, String> {
    // A model sometimes wraps the card once more in "args": take it from there.
    let args = args.get("args").filter(|a| a.is_object()).unwrap_or(args);
    let mut card_val = if args.get("card").is_some_and(|v| v.is_object()) {
        args["card"].clone()
    } else {
        args.clone()
    };
    let Some(obj) = card_val.as_object_mut() else {
        return Err("emit_ui_card requires a card JSON object".to_string());
    };
    obj.remove("_thread");
    // A card with no kind is a summary: that is what models forget to name.
    if !obj.contains_key("kind") && !obj.contains_key("type") {
        obj.insert("kind".to_string(), json!("SummaryCard"));
    }
    obj.remove("_person_id");
    let has_id = obj
        .get("id")
        .and_then(|v| v.as_str())
        .is_some_and(|s| !s.trim().is_empty());
    if !has_id {
        let kind_pfx = obj
            .get("kind")
            .or_else(|| obj.get("type"))
            .and_then(|v| v.as_str())
            .unwrap_or("card");
        obj.insert("id".to_string(), json!(next_card_id(kind_pfx)));
    }
    // A summary card with content but no title gets one from its topic; an empty one still errors, so the model fixes it.
    if card_val["kind"] == json!("SummaryCard") && (card_val["fields"].as_array().is_some_and(|f| !f.is_empty()) || card_val["summary"].as_str().is_some_and(|t| !t.trim().is_empty())) && card_val["title"].as_str().is_none_or(|t| t.trim().is_empty()) {
        let t = match card_val["topic"].as_str() { Some("job") => "Job status", Some("email") => "Email draft", Some("estimate") => "Estimate", Some("change") => "Change", Some("website") => "Website", _ => "Summary" };
        card_val["title"] = json!(t);
    }
    // One email draft, one card: a second email card within two minutes revises the first instead of sitting beside it.
    if card_val["topic"] == json!("email") && card_val["kind"] == json!("SummaryCard") {
        let now = now_millis();
        let recent = list_cards_for_thread(person_data_dir, thread_id).into_iter().rev().find(|c| matches!(&c.card, UiCard::SummaryCard { topic, .. } if topic == "email") && now.saturating_sub(c.updated_ms) < 120_000);
        if let Some(prev) = recent {
            card_val["id"] = json!(prev.card.id());
        }
    }
    let card = UiCard::from_json(&card_val)?;
    let _ = upsert_card(person_data_dir, thread_id, "", &card)?;
    Ok(card)
}

/// Extract a decision ID such as `d170000-1` from parked tool output strings.
pub fn extract_decision_id_from_text(text: &str) -> Option<String> {
    for needle in ["(decision ", "decision "] {
        let mut search_from = 0usize;
        while let Some(pos) = text[search_from..].find(needle) {
            let start = search_from + pos + needle.len();
            let rest = &text[start..];
            let token: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .collect();
            if !token.is_empty() && token.starts_with('d') && token.len() >= 3 {
                return Some(token);
            }
            search_from = start;
        }
    }
    None
}

/// Id prefix of the card that undoes a delete; the revision id follows it.
pub const UNDO_DELETE_PREFIX: &str = "undo-del-";

/// The one-button card shown after the agent deletes a file.
pub fn undo_delete_card(person_data_dir: &Path, workspace_dir: &Path, path: &str) -> Option<UiCard> {
    let rel = path.trim().trim_start_matches("./");
    let revision = crate::file_history::list_revisions(person_data_dir, workspace_dir, rel)
        .ok()?
        .into_iter()
        .find(|r| r.reason == "delete")?;
    Some(UiCard::QuickChoiceCard {
        id: format!("{UNDO_DELETE_PREFIX}{}", revision.rev_id),
        prompt: scrub_user_text(&truncate(&format!("Deleted {rel}"), 300)),
        choices: vec![UiChoice {
            id: "undo".to_string(),
            label: "Undo".to_string(),
            description: None,
        }],
        selected_id: None,
    })
}

/// One value of a call in words: a name or an address out of an object, a list joined with commas.
pub fn words(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.trim().to_string(),
        Value::Array(a) => a.iter().map(words).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", "),
        Value::Object(o) => ["email", "address", "name", "filename", "path"].iter().find_map(|k| o.get(*k)?.as_str()).map_or_else(|| v.to_string(), str::to_string),
        other => other.to_string(),
    }
}

/// What a person reads before saying yes to something leaving Ergon: who it goes to and what it says, never the raw call.
pub fn plain_args(args: &Value) -> String {
    const FIRST: [&str; 4] = ["to", "cc", "bcc", "subject"];
    const BODY: [&str; 4] = ["body", "message", "text", "content"];
    let Some(map) = args.as_object() else { return words(args) };
    let mut keys: Vec<&String> = map.keys().filter(|k| !k.starts_with('_')).collect();
    keys.sort_by_key(|k| (BODY.contains(&k.as_str()), FIRST.iter().position(|f| *f == k.as_str()).unwrap_or(FIRST.len())));
    let mut lines = Vec::new();
    for key in keys {
        let value = words(&map[key]);
        if value.is_empty() {
            continue;
        }
        if BODY.contains(&key.as_str()) {
            lines.push(format!("\n{value}"));
        } else {
            let label = key.replace('_', " ");
            let mut chars = label.chars();
            let first: String = chars.next().into_iter().flat_map(char::to_uppercase).collect();
            lines.push(format!("{first}{}: {value}", chars.as_str()));
        }
    }
    let text = lines.join("\n");
    if text.chars().count() > 500 { format!("{}…", text.chars().take(500).collect::<String>()) } else { text }
}

/// Build a validated `PermissionGateCard` for a newly parked decision.
pub fn permission_gate_card(
    decision_id: &str,
    tool: &str,
    path: Option<&str>,
    summary: &str,
    impact: &str,
    risk_tier: &str,
    diff_preview: Option<String>,
) -> UiCard {
    let title = match tool {
        "delete_file" => match path {
            Some(p) if !p.trim().is_empty() => format!("Approve deleting {}", p.trim()),
            _ => "Approve file deletion".to_string(),
        },
        "build_tool" => "Approve new workspace tool".to_string(),
        "send_mail" => "Send this email?".to_string(),
        "run_plugin_action" => "Check this before it goes out".to_string(),
        "invoke_connector" => "Approve sending".to_string(),
        "run_cli_adapter" => "Approve running a program".to_string(),
        "desktop_action" => "Approve work on your computer".to_string(),
        "budget_gate" => "Approve budget threshold".to_string(),
        "request_checkpoint" => "Input needed to continue".to_string(),
        "flag_decision" => "Needs your yes".to_string(),
        other if other.starts_with("mcp.") => format!("Approve {}", other.trim_start_matches("mcp.")),
        _ => "Approval required".to_string(),
    };
    let clean_summary = scrub_user_text(&truncate(summary.trim(), 560));
    let clean_impact = scrub_user_text(&truncate(impact.trim(), 380));
    let tier = match risk_tier {
        "low" | "medium" | "high" => risk_tier.to_string(),
        _ => "medium".to_string(),
    };
    UiCard::PermissionGateCard {
        id: format!("perm-{decision_id}"),
        decision_id: decision_id.to_string(),
        title: scrub_user_text(&title),
        summary: if clean_summary.is_empty() {
            title
        } else {
            clean_summary
        },
        impact: clean_impact,
        risk_tier: tier,
        diff_preview: diff_preview.map(|d| truncate(&scrub_user_text(&d), 2200)),
        status: "pending".to_string(),
        yes: String::new(),
        group: String::new(),
    }
}

/// Inspect plugin/OAuth state and build a `SetupWizardCard` when a plugin needs
/// OAuth2 sign-in or credential configuration before running.
pub fn setup_wizard_card_for_plugin(
    root_data_dir: &Path,
    person_cfg: &Config,
    person_id: &str,
    plugin_id: &str,
    request_origin: &str,
) -> Option<UiCard> {
    let pid = plugin_id.trim();
    if pid.is_empty() {
        return None;
    }
    let spec = plugins::find_plugin_for_person(&person_cfg.data_dir, pid);
    let app_name = spec
        .as_ref()
        .map(|s| s.name.clone())
        .unwrap_or_else(|| pid.to_string());

    if let Some(provider) = plugin_cloud::provider_for_plugin(pid) {
        let origin = if request_origin.trim().is_empty() {
            "http://127.0.0.1:8787"
        } else {
            request_origin.trim()
        };
        let suites =
            plugin_cloud::list_oauth_suites_json(root_data_dir, &person_cfg.data_dir, origin);
        let suite_entry = suites["suites"]
            .as_array()
            .and_then(|arr| arr.iter().find(|s| s["provider"].as_str() == Some(provider)));
        if suite_entry.and_then(|s| s["connected"].as_bool()) == Some(true) {
            return None;
        }
        let app_configured =
            suite_entry.and_then(|s| s["app_configured"].as_bool()) == Some(true);
        // Only an administrator can set the company's connection up; anyone
        // else would get a form they cannot fill in.
        if !app_configured && !crate::desktop_control::is_caller_admin(root_data_dir, person_id) {
            return None;
        }
        // Opened from the page, so the sign-in comes back to the address the person uses.
        let oauth_start_url = Some(format!("/api/plugins/oauth/start?provider={provider}&return_to=%2F%3Fface%3Dchat"));
        let mut fields = Vec::new();
        if !app_configured {
            fields.push(WizardField {
                name: "client_id".to_string(),
                label: format!("{} OAuth Client ID", plugin_cloud::suite_label(provider)),
                kind: "text".to_string(),
                required: true,
                placeholder: Some("Paste OAuth Client ID...".to_string()),
            });
            fields.push(WizardField {
                name: "client_secret".to_string(),
                label: "OAuth Client Secret".to_string(),
                kind: "secret".to_string(),
                required: false,
                placeholder: Some("Optional for PKCE public apps".to_string()),
            });
            if provider == "microsoft" {
                fields.push(WizardField {
                    name: "tenant".to_string(),
                    label: "Microsoft Tenant ID".to_string(),
                    kind: "text".to_string(),
                    required: false,
                    placeholder: Some("common".to_string()),
                });
            }
        }
        return Some(UiCard::SetupWizardCard {
            id: next_card_id("setup"),
            plugin_id: pid.to_string(),
            app_name: scrub_user_text(&app_name),
            auth_kind: "oauth2".to_string(),
            oauth_start_url,
            fields,
            status: "pending".to_string(),
            connected_label: None,
        });
    }

    let spec = spec?;
    if let Some(fields) = crate::app_connect::wizard_fields(&person_cfg.data_dir, pid) {
        return Some(UiCard::SetupWizardCard {
            id: next_card_id("setup"),
            plugin_id: pid.to_string(),
            app_name: scrub_user_text(&app_name),
            auth_kind: "api_key".to_string(),
            oauth_start_url: None,
            fields,
            status: "pending".to_string(),
            connected_label: None,
        });
    }
    let auth_kind = if spec.local_ready {
        "local_cli".to_string()
    } else {
        "api_key".to_string()
    };
    let fields = if spec.local_ready {
        Vec::new()
    } else {
        vec![
            WizardField {
                name: "endpoint_url".to_string(),
                label: format!("{app_name} Webhook or API URL"),
                kind: "url".to_string(),
                required: false,
                placeholder: Some("https://...".to_string()),
            },
            WizardField {
                name: "api_key".to_string(),
                label: format!("{app_name} API Token"),
                kind: "secret".to_string(),
                required: true,
                placeholder: Some("Paste token...".to_string()),
            },
        ]
    };
    Some(UiCard::SetupWizardCard {
        id: next_card_id("setup"),
        plugin_id: pid.to_string(),
        app_name: scrub_user_text(&app_name),
        auth_kind,
        oauth_start_url: None,
        fields,
        status: "pending".to_string(),
        connected_label: None,
    })
}

/// Build a `SetupWizardCard` from a `plugin_detect` recommendation entry when
/// the app is not yet connected.
pub fn setup_wizard_card_from_recommendation(
    root_data_dir: &Path,
    person_cfg: &Config,
    person_id: &str,
    rec: &Value,
    request_origin: &str,
) -> Option<UiCard> {
    let pid = rec["plugin_id"].as_str()?.trim();
    if pid.is_empty() {
        return None;
    }
    setup_wizard_card_for_plugin(root_data_dir, person_cfg, person_id, pid, request_origin)
}

/// Build a validated `SupportTicketCard` from `support_tickets::SupportTicket::to_json()`.
pub fn support_ticket_card_from_ticket(ticket_json: &Value) -> Option<UiCard> {
    let ticket_id = ticket_json["id"].as_str()?.trim().to_string();
    let title = ticket_json["title"].as_str().unwrap_or("Support request").trim().to_string();
    if ticket_id.is_empty() || title.is_empty() {
        return None;
    }
    let status = match ticket_json["status"].as_str().unwrap_or("open") {
        "open" | "triaging" | "in_progress" | "verifying" | "resolved" | "escalated_human" => {
            ticket_json["status"].as_str().unwrap().to_string()
        }
        _ => "open".to_string(),
    };
    let filed_by = match ticket_json["filed_by"].as_str().unwrap_or("agent") {
        "employee" => "employee".to_string(),
        _ => "agent".to_string(),
    };
    let remote_active = ticket_json["remote_active"].as_bool().unwrap_or(false);
    let resolution_summary = ticket_json["resolution"]
        .as_str()
        .or_else(|| ticket_json["resolution_summary"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| scrub_user_text(&truncate(s, 480)));
    Some(UiCard::SupportTicketCard {
        id: format!("ticket-{ticket_id}"),
        ticket_id,
        title: scrub_user_text(&truncate(&title, 150)),
        status,
        filed_by,
        remote_active,
        resolution_summary,
    })
}
