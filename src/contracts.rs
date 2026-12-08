//! Frozen v0.50 Wire Contracts for Ergon:
//! - Strict A2UI declarative inline card catalog (7 validated variants, zero raw HTML/JSX)
//! - Plain-English streaming thought events (`thought_delta`)
//! - Native Swarm Overview (`plan.json`) & tool-activity stream types
//! - Bidirectional Reverse-Tunnel RPC envelope types
//! - User-facing jargon scrubbing (`#155` clean internal names)

use serde_json::{json, Value};

/// Scrub internal engine names (`Rune`) before
/// surfacing thoughts, labels, or summaries to employees or logs.
pub fn scrub_user_text(raw: &str) -> String {
    let mut out = raw.to_string();
    for (pat, rep) in [
        ("Rune script", "workflow script"),
        ("Rune skill", "workflow"),
        ("Rune VM", "workflow engine"),
        ("Rune", "workflow"),
    ] {
        if out.contains(pat) {
            out = out.replace(pat, rep);
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThoughtStep {
    pub id: String,
    pub agent: String,
    pub stage: String,
    pub text: String,
    pub elapsed_ms: u64,
    pub done: bool,
    pub ts_ms: u64,
}

impl ThoughtStep {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "agent": self.agent,
            "stage": self.stage,
            "text": scrub_user_text(&self.text),
            "elapsed_ms": self.elapsed_ms,
            "done": self.done,
            "ts_ms": self.ts_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let text = v["text"].as_str()?.trim();
        if text.is_empty() {
            return None;
        }
        Some(Self {
            id: v["id"].as_str().unwrap_or("thought-1").to_string(),
            agent: v["agent"].as_str().unwrap_or("ergon").to_string(),
            stage: v["stage"].as_str().unwrap_or("working").to_string(),
            text: scrub_user_text(text),
            elapsed_ms: v["elapsed_ms"].as_u64().unwrap_or(0),
            done: v["done"].as_bool().unwrap_or(false),
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WizardField {
    pub name: String,
    pub label: String,
    pub kind: String, // text | secret | url | select
    pub required: bool,
    pub placeholder: Option<String>,
}

/// Strictly validated declarative inline card catalog (`A2UI`).
/// Rejects raw HTML/script payloads so every card renders natively
/// through Ergon's house-frontend component tokens.
#[derive(Clone, Debug, PartialEq)]
pub enum UiCard {
    PermissionGateCard {
        id: String,
        decision_id: String,
        title: String,
        summary: String,
        impact: String,
        risk_tier: String, // low | medium | high
        diff_preview: Option<String>,
        status: String, // pending | approved | denied | revised
        /// What the yes button says when "Yes, go ahead" would hide the act ("Erase for good").
        yes: String,
        /// Cards with the same group (rows for one web app) are shown and answered together; empty means alone.
        group: String,
    },
    SetupWizardCard {
        id: String,
        plugin_id: String,
        app_name: String,
        auth_kind: String, // oauth2 | api_key | local_cli | form
        oauth_start_url: Option<String>,
        fields: Vec<WizardField>,
        status: String, // pending | connecting | connected | dismissed
        connected_label: Option<String>,
    },
    SwarmProgressCard {
        id: String,
        swarm_id: String,
        title: String,
        stage_label: String,
        stages: Vec<Value>,
        workers: Vec<Value>,
        active_thought: Option<String>,
        latest_capture_url: Option<String>,
        status: String, // running | waiting | done | error
    },
    DeliverableCard {
        id: String,
        title: String,
        path: String,
        kind: String, // document | spreadsheet | report | archive | code
        summary: String,
        citations: Vec<String>,
        download_url: String,
    },
    DataOutputCard {
        id: String,
        title: String,
        format: String, // table | chart | metrics
        columns: Vec<String>,
        rows: Vec<Vec<Value>>,
        series: Vec<Value>,
        summary: Option<String>,
    },
    /// One answer at a glance: a job, an email draft, a quote, a changed record or a website change.
    SummaryCard {
        id: String,
        topic: String, // job | email | estimate | change | website
        title: String,
        status: Option<String>,
        summary: Option<String>,
        fields: Vec<Value>, // {label, value, before?}
        link_url: Option<String>,
        link_label: Option<String>,
    },
    SupportTicketCard {
        id: String,
        ticket_id: String,
        title: String,
        status: String,   // open | triaging | in_progress | verifying | resolved | escalated_human
        filed_by: String, // employee | agent
        remote_active: bool,
        resolution_summary: Option<String>,
    },
    QuickChoiceCard {
        id: String,
        prompt: String,
        choices: Vec<UiChoice>,
        selected_id: Option<String>,
    },
}

fn contains_unsafe_markup(s: &str) -> bool {
    let low = s.to_ascii_lowercase();
    low.contains("<script")
        || low.contains("javascript:")
        || low.contains("onerror=")
        || low.contains("onload=")
        || low.contains("<iframe")
}

fn validate_safe_text(s: &str, max_len: usize, field: &str) -> Result<String, String> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Err(format!("ui_card.{field} cannot be empty"));
    }
    if contains_unsafe_markup(trimmed) {
        return Err(format!("ui_card.{field} contains disallowed markup"));
    }
    Ok(scrub_user_text(&crate::truncate(trimmed, max_len)))
}

fn validate_opt_safe_url(raw: Option<&str>, field: &str) -> Result<Option<String>, String> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let clean = crate::library::validate_app_url(s)
        .map_err(|e| format!("ui_card.{field}: {e}"))?;
    Ok(Some(clean))
}

impl UiCard {
    pub fn id(&self) -> &str {
        match self {
            UiCard::PermissionGateCard { id, .. }
            | UiCard::SetupWizardCard { id, .. }
            | UiCard::SwarmProgressCard { id, .. }
            | UiCard::DeliverableCard { id, .. }
            | UiCard::DataOutputCard { id, .. }
            | UiCard::SummaryCard { id, .. }
            | UiCard::SupportTicketCard { id, .. }
            | UiCard::QuickChoiceCard { id, .. } => id,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            UiCard::PermissionGateCard { .. } => "PermissionGateCard",
            UiCard::SetupWizardCard { .. } => "SetupWizardCard",
            UiCard::SwarmProgressCard { .. } => "SwarmProgressCard",
            UiCard::DeliverableCard { .. } => "DeliverableCard",
            UiCard::DataOutputCard { .. } => "DataOutputCard",
            UiCard::SummaryCard { .. } => "SummaryCard",
            UiCard::SupportTicketCard { .. } => "SupportTicketCard",
            UiCard::QuickChoiceCard { .. } => "QuickChoiceCard",
        }
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let kind = v["kind"]
            .as_str()
            .or_else(|| v["type"].as_str())
            .map(str::trim)
            .ok_or("ui_card requires kind")?;
        let id = validate_safe_text(v["id"].as_str().unwrap_or(""), 96, "id")?;

        match kind {
            "PermissionGateCard" => Ok(UiCard::PermissionGateCard {
                id,
                decision_id: validate_safe_text(
                    v["decision_id"].as_str().unwrap_or(""),
                    96,
                    "decision_id",
                )?,
                title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                summary: validate_safe_text(v["summary"].as_str().unwrap_or(""), 600, "summary")?,
                impact: v["impact"]
                    .as_str()
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 400)))
                    .unwrap_or_default(),
                risk_tier: match v["risk_tier"].as_str().unwrap_or("medium") {
                    s @ ("low" | "medium" | "high") => s.to_string(),
                    _ => "medium".to_string(),
                },
                diff_preview: v["diff_preview"]
                    .as_str()
                    .filter(|s| !contains_unsafe_markup(s))
                    .map(|s| crate::truncate(s, 2400)),
                status: match v["status"].as_str().unwrap_or("pending") {
                    s @ ("pending" | "approved" | "denied" | "revised" | "failed") => s.to_string(),
                    _ => "pending".to_string(),
                },
                yes: validate_safe_text(v["yes"].as_str().unwrap_or(""), 40, "yes").unwrap_or_default(),
                group: validate_safe_text(v["group"].as_str().unwrap_or(""), 160, "group").unwrap_or_default(),
            }),
            "SetupWizardCard" => {
                let mut fields = Vec::new();
                if let Some(arr) = v["fields"].as_array() {
                    for f in arr.iter().take(12) {
                        let name = f["name"].as_str().unwrap_or("").trim();
                        let label = f["label"].as_str().unwrap_or(name).trim();
                        if name.is_empty() || contains_unsafe_markup(name) || contains_unsafe_markup(label) {
                            continue;
                        }
                        fields.push(WizardField {
                            name: name.to_string(),
                            label: scrub_user_text(label),
                            kind: match f["kind"].as_str().unwrap_or("text") {
                                s @ ("secret" | "url" | "select") => s.to_string(),
                                _ => "text".to_string(),
                            },
                            required: f["required"].as_bool().unwrap_or(false),
                            placeholder: f["placeholder"]
                                .as_str()
                                .filter(|s| !contains_unsafe_markup(s))
                                .map(|s| s.to_string()),
                        });
                    }
                }
                Ok(UiCard::SetupWizardCard {
                    id,
                    plugin_id: validate_safe_text(
                        v["plugin_id"].as_str().unwrap_or(""),
                        96,
                        "plugin_id",
                    )?,
                    app_name: validate_safe_text(
                        v["app_name"].as_str().unwrap_or(""),
                        120,
                        "app_name",
                    )?,
                    auth_kind: match v["auth_kind"].as_str().unwrap_or("oauth2") {
                        s @ ("oauth2" | "api_key" | "local_cli" | "form") => s.to_string(),
                        _ => "oauth2".to_string(),
                    },
                    oauth_start_url: validate_opt_safe_url(
                        v["oauth_start_url"].as_str(),
                        "oauth_start_url",
                    )?,
                    fields,
                    status: match v["status"].as_str().unwrap_or("pending") {
                        s @ ("pending" | "connecting" | "connected" | "dismissed") => s.to_string(),
                        _ => "pending".to_string(),
                    },
                    connected_label: v["connected_label"]
                        .as_str()
                        .filter(|s| !contains_unsafe_markup(s))
                        .map(|s| scrub_user_text(&crate::truncate(s.trim(), 120))),
                })
            }
            "SwarmProgressCard" => Ok(UiCard::SwarmProgressCard {
                id,
                swarm_id: validate_safe_text(
                    v["swarm_id"].as_str().unwrap_or(""),
                    96,
                    "swarm_id",
                )?,
                title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                stage_label: v["stage_label"]
                    .as_str()
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 120)))
                    .unwrap_or_else(|| "Working".to_string()),
                stages: v["stages"].as_array().cloned().unwrap_or_default(),
                workers: v["workers"].as_array().cloned().unwrap_or_default(),
                active_thought: v["active_thought"]
                    .as_str()
                    .filter(|s| !contains_unsafe_markup(s))
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 240))),
                latest_capture_url: validate_opt_safe_url(
                    v["latest_capture_url"].as_str(),
                    "latest_capture_url",
                )?,
                status: match v["status"].as_str().unwrap_or("running") {
                    s @ ("running" | "waiting" | "done" | "error") => s.to_string(),
                    _ => "running".to_string(),
                },
            }),
            "DeliverableCard" => Ok(UiCard::DeliverableCard {
                id,
                title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                path: validate_safe_text(v["path"].as_str().unwrap_or(""), 260, "path")?,
                kind: match v["kind"].as_str().unwrap_or("document") {
                    s @ ("document" | "spreadsheet" | "report" | "archive" | "code") => s.to_string(),
                    _ => "document".to_string(),
                },
                summary: v["summary"]
                    .as_str()
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 400)))
                    .unwrap_or_default(),
                citations: v["citations"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .filter(|s| !contains_unsafe_markup(s))
                            .take(24)
                            .map(|s| s.to_string())
                            .collect()
                    })
                    .unwrap_or_default(),
                download_url: validate_opt_safe_url(v["download_url"].as_str(), "download_url")?
                    .unwrap_or_default(),
            }),
            "DataOutputCard" => Ok(UiCard::DataOutputCard {
                id,
                title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                format: match v["format"].as_str().unwrap_or("table") {
                    s @ ("table" | "chart" | "metrics") => s.to_string(),
                    _ => "table".to_string(),
                },
                columns: v["columns"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .filter(|s| !contains_unsafe_markup(s))
                            .take(24)
                            .map(scrub_user_text)
                            .collect()
                    })
                    .unwrap_or_default(),
                rows: v["rows"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .take(100)
                            .filter_map(|r| r.as_array().cloned())
                            .collect()
                    })
                    .unwrap_or_default(),
                series: v["series"]
                    .as_array()
                    .map(|a| a.iter().take(64).cloned().collect())
                    .unwrap_or_default(),
                summary: v["summary"]
                    .as_str()
                    .filter(|s| !contains_unsafe_markup(s))
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 300))),
            }),
            "SummaryCard" => {
                let text = |x: &Value, max: usize| {
                    x.as_str()
                        .map(str::trim)
                        .filter(|t| !t.is_empty() && !contains_unsafe_markup(t))
                        .map(|t| scrub_user_text(&crate::truncate(t, max)))
                };
                Ok(UiCard::SummaryCard {
                    id,
                    topic: match v["topic"].as_str() {
                        Some(t @ ("job" | "email" | "estimate" | "change" | "website")) => t.to_string(),
                        _ => "change".to_string(),
                    },
                    title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                    status: text(&v["status"], 40),
                    summary: text(&v["summary"], 600),
                    fields: v["fields"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|f| {
                                    let (label, value) = (text(&f["label"], 60)?, text(&f["value"], 400)?);
                                    Some(json!({ "label": label, "value": value, "before": text(&f["before"], 400) }))
                                })
                                .take(12)
                                .collect()
                        })
                        .unwrap_or_default(),
                    link_url: validate_opt_safe_url(v["link_url"].as_str(), "link_url")?,
                    link_label: text(&v["link_label"], 60),
                })
            }
            "SupportTicketCard" => Ok(UiCard::SupportTicketCard {
                id,
                ticket_id: validate_safe_text(
                    v["ticket_id"].as_str().unwrap_or(""),
                    96,
                    "ticket_id",
                )?,
                title: validate_safe_text(v["title"].as_str().unwrap_or(""), 160, "title")?,
                status: match v["status"].as_str().unwrap_or("open") {
                    s @ ("open" | "triaging" | "in_progress" | "verifying" | "resolved"
                    | "escalated_human") => s.to_string(),
                    _ => "open".to_string(),
                },
                filed_by: match v["filed_by"].as_str().unwrap_or("employee") {
                    "agent" => "agent".to_string(),
                    _ => "employee".to_string(),
                },
                remote_active: v["remote_active"].as_bool().unwrap_or(false),
                resolution_summary: v["resolution_summary"]
                    .as_str()
                    .filter(|s| !contains_unsafe_markup(s))
                    .map(|s| scrub_user_text(&crate::truncate(s.trim(), 500))),
            }),
            "QuickChoiceCard" => {
                let mut choices = Vec::new();
                if let Some(arr) = v["choices"].as_array() {
                    for c in arr.iter().take(8) {
                        let cid = c["id"].as_str().unwrap_or("").trim();
                        let label = c["label"].as_str().unwrap_or("").trim();
                        if cid.is_empty()
                            || label.is_empty()
                            || contains_unsafe_markup(cid)
                            || contains_unsafe_markup(label)
                        {
                            continue;
                        }
                        choices.push(UiChoice {
                            id: cid.to_string(),
                            label: scrub_user_text(label),
                            description: c["description"]
                                .as_str()
                                .filter(|s| !contains_unsafe_markup(s))
                                .map(|s| scrub_user_text(&crate::truncate(s.trim(), 200))),
                        });
                    }
                }
                if choices.is_empty() {
                    return Err("QuickChoiceCard requires at least one choice".to_string());
                }
                Ok(UiCard::QuickChoiceCard {
                    id,
                    prompt: validate_safe_text(v["prompt"].as_str().unwrap_or(""), 300, "prompt")?,
                    choices,
                    selected_id: v["selected_id"].as_str().map(|s| s.to_string()),
                })
            }
            other => Err(format!("unsupported ui_card kind '{other}'")),
        }
    }

    pub fn to_json(&self) -> Value {
        match self {
            UiCard::PermissionGateCard {
                id,
                decision_id,
                title,
                summary,
                impact,
                risk_tier,
                diff_preview,
                status,
                yes,
                group,
            } => json!({
                "id": id,
                "kind": "PermissionGateCard",
                "yes": yes,
                "group": group,
                "decision_id": decision_id,
                "title": title,
                "summary": summary,
                "impact": impact,
                "risk_tier": risk_tier,
                "diff_preview": diff_preview,
                "status": status,
            }),
            UiCard::SetupWizardCard {
                id,
                plugin_id,
                app_name,
                auth_kind,
                oauth_start_url,
                fields,
                status,
                connected_label,
            } => json!({
                "id": id,
                "kind": "SetupWizardCard",
                "plugin_id": plugin_id,
                "app_name": app_name,
                "auth_kind": auth_kind,
                "oauth_start_url": oauth_start_url,
                "fields": fields.iter().map(|f| json!({
                    "name": f.name,
                    "label": f.label,
                    "kind": f.kind,
                    "required": f.required,
                    "placeholder": f.placeholder,
                })).collect::<Vec<_>>(),
                "status": status,
                "connected_label": connected_label,
            }),
            UiCard::SwarmProgressCard {
                id,
                swarm_id,
                title,
                stage_label,
                stages,
                workers,
                active_thought,
                latest_capture_url,
                status,
            } => json!({
                "id": id,
                "kind": "SwarmProgressCard",
                "swarm_id": swarm_id,
                "title": title,
                "stage_label": stage_label,
                "stages": stages,
                "workers": workers,
                "active_thought": active_thought,
                "latest_capture_url": latest_capture_url,
                "status": status,
            }),
            UiCard::DeliverableCard {
                id,
                title,
                path,
                kind,
                summary,
                citations,
                download_url,
            } => json!({
                "id": id,
                "kind": "DeliverableCard",
                "title": title,
                "path": path,
                "file_kind": kind,
                "summary": summary,
                "citations": citations,
                "download_url": download_url,
            }),
            UiCard::DataOutputCard {
                id,
                title,
                format,
                columns,
                rows,
                series,
                summary,
            } => json!({
                "id": id,
                "kind": "DataOutputCard",
                "title": title,
                "format": format,
                "columns": columns,
                "rows": rows,
                "series": series,
                "summary": summary,
            }),
            UiCard::SummaryCard { id, topic, title, status, summary, fields, link_url, link_label } => json!({
                "id": id,
                "kind": "SummaryCard",
                "topic": topic,
                "title": title,
                "status": status,
                "summary": summary,
                "fields": fields,
                "link_url": link_url,
                "link_label": link_label,
            }),
            UiCard::SupportTicketCard {
                id,
                ticket_id,
                title,
                status,
                filed_by,
                remote_active,
                resolution_summary,
            } => json!({
                "id": id,
                "kind": "SupportTicketCard",
                "ticket_id": ticket_id,
                "title": title,
                "status": status,
                "filed_by": filed_by,
                "remote_active": remote_active,
                "resolution_summary": resolution_summary,
            }),
            UiCard::QuickChoiceCard {
                id,
                prompt,
                choices,
                selected_id,
            } => json!({
                "id": id,
                "kind": "QuickChoiceCard",
                "prompt": prompt,
                "choices": choices.iter().map(|c| json!({
                    "id": c.id,
                    "label": c.label,
                    "description": c.description,
                })).collect::<Vec<_>>(),
                "selected_id": selected_id,
            }),
        }
    }
}

#[cfg(test)]
mod summary_card_tests {
    use super::*;

    #[test]
    fn summary_card_keeps_fields_and_refuses_markup() {
        let card = UiCard::from_json(&json!({
            "kind": "SummaryCard", "id": "c1", "topic": "change", "title": "Price updated", "status": "Saved",
            "fields": [{"label": "Unit price", "value": "$12", "before": "$10"}, {"label": "", "value": "dropped"}],
            "link_url": "/apps/board", "link_label": "Open"
        })).unwrap();
        let j = card.to_json();
        assert_eq!(j["kind"], "SummaryCard");
        assert_eq!(j["fields"].as_array().unwrap().len(), 1);
        assert_eq!(j["fields"][0]["before"], "$10");
        assert!(UiCard::from_json(&json!({"kind": "SummaryCard", "id": "c2", "title": "<script>x</script>"})).is_err());
        assert!(UiCard::from_json(&json!({"kind": "SummaryCard", "id": "c3", "title": "T", "link_url": "javascript:alert(1)"})).is_err());
    }
}

#[cfg(test)]
mod card_defaults_tests {
    use super::*;

    /// The agent's `ui_card` call may leave out any choice field: the card then takes its usual value, and the request must not die.
    #[test]
    fn a_card_that_leaves_out_its_choice_fields_takes_the_usual_value() {
        let make = |v: Value| UiCard::from_json(&v).unwrap().to_json();
        let gate = make(json!({"kind": "PermissionGateCard", "id": "c1", "decision_id": "d1", "title": "Send it?", "summary": "One email"}));
        assert_eq!((gate["risk_tier"].as_str(), gate["status"].as_str()), (Some("medium"), Some("pending")));
        let wizard = make(json!({"kind": "SetupWizardCard", "id": "c2", "plugin_id": "outlook", "app_name": "Outlook"}));
        assert_eq!((wizard["auth_kind"].as_str(), wizard["status"].as_str()), (Some("oauth2"), Some("pending")));
        let swarm = make(json!({"kind": "SwarmProgressCard", "id": "c3", "swarm_id": "s1", "title": "Checking"}));
        assert_eq!(swarm["status"], "running");
        let file = make(json!({"type": "DeliverableCard", "id": "c4", "title": "Quote", "path": "quote.txt"}));
        assert_eq!(file["file_kind"], "document");
        let data = make(json!({"kind": "DataOutputCard", "id": "c5", "title": "Jobs"}));
        assert_eq!(data["format"], "table");
        let ticket = make(json!({"kind": "SupportTicketCard", "id": "c6", "ticket_id": "t1", "title": "Printer"}));
        assert_eq!(ticket["status"], "open");
        // What they do say still counts.
        let said = make(json!({"kind": "PermissionGateCard", "id": "c7", "decision_id": "d2", "title": "Erase?", "summary": "Sam", "risk_tier": "high", "status": "approved"}));
        assert_eq!((said["risk_tier"].as_str(), said["status"].as_str()), (Some("high"), Some("approved")));
    }
}
