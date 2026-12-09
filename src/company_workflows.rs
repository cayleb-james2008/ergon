//! Shared Company Workflows Store (`<root_data_dir>/company/workflows.json`).
//!
//! Persists mapped, taught, noticed, imported, and told workflows with `0600`
//! POSIX permissions, atomic temp+rename writes, file locking, and the exact
//! RBAC/scope rules enforced by `company_memory` (`company`, `managers`,
//! `role:<r>`, `client:<c>`). Never reads or leaks private `memory.md`.

use crate::auth::Role;
use crate::company_db::{
    allowed_client_ids_for_memory, can_read_scope, can_read_scope_with_org,
    contains_secret_or_host_path, normalize_scope,
};
use crate::library::LibraryItem;
use crate::records::{now_millis, valid_entity_id};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{backup_corrupt, slugify, truncate, valid_person_id};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_TEXT_LEN: usize = 500;
const MAX_STEPS: usize = 64;
const MAX_HANDOFFS: usize = 32;

static WORKFLOW_SEQ: AtomicU64 = AtomicU64::new(0);

/// Path to `<root_data_dir>/company/workflows.json`.
pub fn company_workflows_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("workflows.json")
}

fn with_workflows_lock<T>(root_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(company_workflows_path(root_data_dir));
    f()
}

fn clean_text(raw: &str, max_len: usize) -> Result<String, (u16, String)> {
    if raw.contains('\0') {
        return Err((400, "workflow text cannot contain null bytes".to_string()));
    }
    let trimmed = raw.trim();
    if contains_secret_or_host_path(trimmed) {
        return Err((
            400,
            "company workflows cannot contain secrets or host paths".to_string(),
        ));
    }
    Ok(truncate(trimmed, max_len))
}

fn clean_str_vec(v: &Value, max_items: usize, max_len: usize) -> Result<Vec<String>, (u16, String)> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for item in v.as_array().into_iter().flatten().take(max_items) {
        let Some(raw) = item.as_str() else { continue };
        let cleaned = clean_text(raw, max_len)?;
        if !cleaned.is_empty() && seen.insert(cleaned.to_ascii_lowercase()) {
            out.push(cleaned);
        }
    }
    Ok(out)
}

fn normalize_cadence(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "irregular" | "as_needed" | "on_demand" | "now and then" | "ad_hoc" => {
            "irregular".to_string()
        }
        "day" | "daily" | "every day" | "everyday" => "day".to_string(),
        "week" | "weekly" | "every week" => "week".to_string(),
        "month" | "monthly" | "every month" => "month".to_string(),
        "quarter" | "quarterly" | "every quarter" => "quarter".to_string(),
        "year" | "yearly" | "annual" | "annually" | "every year" => "year".to_string(),
        other => truncate(other, 32),
    }
}

fn normalize_state(raw: &str, has_tool: bool) -> Result<String, (u16, String)> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Ok(if has_tool { "automated" } else { "manual" }.to_string());
    }
    match s.as_str() {
        "manual" | "assisted" | "automated" => Ok(s),
        _ => Err((
            400,
            "invalid state: expected 'manual', 'assisted', or 'automated'".to_string(),
        )),
    }
}

fn normalize_source(raw: &str) -> Result<String, (u16, String)> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return Ok("told".to_string());
    }
    match s.as_str() {
        "mapped" | "taught" | "noticed" | "imported" | "told" => Ok(s),
        _ => Err((
            400,
            "invalid source: expected 'mapped', 'taught', 'noticed', 'imported', or 'told'"
                .to_string(),
        )),
    }
}

fn normalize_minutes(v: &Value) -> Result<Option<f64>, (u16, String)> {
    if v.is_null() {
        return Ok(None);
    }
    crate::improve::measured::minutes_arg(v)
        .map(Some)
        .ok_or_else(|| {
            (
                400,
                "invalid minutes_per_run: expected a number between 1 and 1440".to_string(),
            )
        })
}

fn normalize_tool_id(v: &Value) -> Result<Option<String>, (u16, String)> {
    if v.is_null() {
        return Ok(None);
    }
    let raw = v.as_str().unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(None);
    }
    if !valid_entity_id(raw) {
        return Err((
            400,
            "invalid library_tool_id: must be 1..=64 lowercase alphanumeric, '-', or '_'"
                .to_string(),
        ));
    }
    Ok(Some(raw.to_string()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowStep {
    pub order: usize,
    pub owner: String,
    pub tool_or_app: String,
    pub input: String,
    pub output: String,
    pub action: String,
    pub evidence_ids: Vec<String>,
}

impl WorkflowStep {
    pub fn to_json(&self) -> Value {
        json!({
            "order": self.order,
            "owner": self.owner,
            "tool_or_app": self.tool_or_app,
            "input": self.input,
            "output": self.output,
            "action": self.action,
            "evidence_ids": self.evidence_ids,
        })
    }

    pub fn from_json(v: &Value, default_order: usize) -> Result<Option<Self>, (u16, String)> {
        if let Some(s) = v.as_str() {
            let action = clean_text(s, MAX_TEXT_LEN)?;
            if action.is_empty() {
                return Ok(None);
            }
            return Ok(Some(Self {
                order: default_order,
                owner: String::new(),
                tool_or_app: String::new(),
                input: String::new(),
                output: String::new(),
                action,
                evidence_ids: Vec::new(),
            }));
        }
        if !v.is_object() {
            return Ok(None);
        }
        let order = v["order"]
            .as_u64()
            .filter(|n| *n > 0)
            .map(|n| n as usize)
            .unwrap_or(default_order);
        let owner = clean_text(v["owner"].as_str().unwrap_or(""), 120)?;
        let tool_or_app = clean_text(
            v["tool_or_app"]
                .as_str()
                .or_else(|| v["tool"].as_str())
                .unwrap_or(""),
            120,
        )?;
        let input = clean_text(v["input"].as_str().unwrap_or(""), MAX_TEXT_LEN)?;
        let output = clean_text(v["output"].as_str().unwrap_or(""), MAX_TEXT_LEN)?;
        let action = clean_text(
            v["action"]
                .as_str()
                .or_else(|| v["what"].as_str())
                .or_else(|| v["description"].as_str())
                .or_else(|| v["title"].as_str())
                .unwrap_or(""),
            MAX_TEXT_LEN,
        )?;
        let ev_val = if v["evidence_ids"].is_array() {
            &v["evidence_ids"]
        } else {
            &v["evidence"]
        };
        let evidence_ids = clean_str_vec(ev_val, 32, 32)?;
        if action.is_empty() && input.is_empty() && output.is_empty() && tool_or_app.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            order,
            owner,
            tool_or_app,
            input,
            output,
            action,
            evidence_ids,
        }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowHandoff {
    pub to: String,
    pub condition: String,
    pub evidence_ids: Vec<String>,
}

impl WorkflowHandoff {
    pub fn to_json(&self) -> Value {
        json!({
            "to": self.to,
            "condition": self.condition,
            "evidence_ids": self.evidence_ids,
        })
    }

    pub fn from_json(v: &Value) -> Result<Option<Self>, (u16, String)> {
        if let Some(s) = v.as_str() {
            let to = clean_text(s, 160)?;
            if to.is_empty() {
                return Ok(None);
            }
            return Ok(Some(Self {
                to,
                condition: String::new(),
                evidence_ids: Vec::new(),
            }));
        }
        if !v.is_object() {
            return Ok(None);
        }
        let to = clean_text(v["to"].as_str().unwrap_or(""), 160)?;
        if to.is_empty() {
            return Ok(None);
        }
        let condition = clean_text(
            v["condition"]
                .as_str()
                .or_else(|| v["when"].as_str())
                .unwrap_or(""),
            MAX_TEXT_LEN,
        )?;
        let ev_val = if v["evidence_ids"].is_array() {
            &v["evidence_ids"]
        } else {
            &v["evidence"]
        };
        let evidence_ids = clean_str_vec(ev_val, 32, 32)?;
        Ok(Some(Self {
            to,
            condition,
            evidence_ids,
        }))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompanyWorkflow {
    pub id: String,
    pub name: String,
    pub trigger: String,
    pub cadence: String,
    pub steps: Vec<WorkflowStep>,
    pub handoffs: Vec<WorkflowHandoff>,
    pub systems: Vec<String>,
    pub minutes_per_run: Option<f64>,
    pub state: String,
    pub library_tool_id: Option<String>,
    pub source: String,
    pub scope: String,
    pub last_confirmed_ms: u64,
    pub author_person_id: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl CompanyWorkflow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "trigger": self.trigger,
            "cadence": self.cadence,
            "steps": self.steps.iter().map(WorkflowStep::to_json).collect::<Vec<_>>(),
            "handoffs": self.handoffs.iter().map(WorkflowHandoff::to_json).collect::<Vec<_>>(),
            "systems": self.systems,
            "minutes_per_run": self.minutes_per_run,
            "state": self.state,
            "library_tool_id": self.library_tool_id,
            "source": self.source,
            "scope": self.scope,
            "last_confirmed_ms": self.last_confirmed_ms,
            "author_person_id": self.author_person_id,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        if !valid_entity_id(&id) {
            return None;
        }
        let name = clean_text(v["name"].as_str()?, 200).ok()?;
        if name.is_empty() {
            return None;
        }
        let scope = normalize_scope(v["scope"].as_str().unwrap_or("company")).ok()?;
        let library_tool_id = normalize_tool_id(&v["library_tool_id"]).ok().flatten();
        let state = normalize_state(v["state"].as_str().unwrap_or(""), library_tool_id.is_some())
            .ok()?;
        let source = normalize_source(v["source"].as_str().unwrap_or("told")).ok()?;
        let trigger = clean_text(v["trigger"].as_str().unwrap_or(""), MAX_TEXT_LEN).ok()?;
        let cadence = normalize_cadence(v["cadence"].as_str().unwrap_or(""));
        let steps = parse_steps(&v["steps"]).ok()?;
        let handoffs = parse_handoffs(&v["handoffs"]).ok()?;
        let systems = merge_systems(clean_str_vec(&v["systems"], 32, 120).ok()?, &steps);
        let minutes_per_run = normalize_minutes(&v["minutes_per_run"]).ok().flatten();
        let author_person_id = v["author_person_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| valid_person_id(s))
            .unwrap_or("default")
            .to_string();
        let created_ms = v["created_ms"].as_u64().unwrap_or(0);
        let updated_ms = v["updated_ms"].as_u64().unwrap_or(created_ms);
        let last_confirmed_ms = v["last_confirmed_ms"].as_u64().unwrap_or(updated_ms);
        Some(Self {
            id,
            name,
            trigger,
            cadence,
            steps,
            handoffs,
            systems,
            minutes_per_run,
            state,
            library_tool_id,
            source,
            scope,
            last_confirmed_ms,
            author_person_id,
            created_ms,
            updated_ms,
        })
    }
}

fn parse_steps(v: &Value) -> Result<Vec<WorkflowStep>, (u16, String)> {
    let mut out = Vec::new();
    for item in v.as_array().into_iter().flatten().take(MAX_STEPS) {
        if let Some(step) = WorkflowStep::from_json(item, out.len() + 1)? {
            out.push(step);
        }
    }
    out.sort_by_key(|s| s.order);
    for (idx, step) in out.iter_mut().enumerate() {
        step.order = idx + 1;
    }
    Ok(out)
}

fn parse_handoffs(v: &Value) -> Result<Vec<WorkflowHandoff>, (u16, String)> {
    let mut out = Vec::new();
    for item in v.as_array().into_iter().flatten().take(MAX_HANDOFFS) {
        if let Some(h) = WorkflowHandoff::from_json(item)? {
            out.push(h);
        }
    }
    Ok(out)
}

fn merge_systems(mut systems: Vec<String>, steps: &[WorkflowStep]) -> Vec<String> {
    let mut seen: BTreeSet<String> = systems.iter().map(|s| s.to_ascii_lowercase()).collect();
    for s in steps {
        let t = s.tool_or_app.trim();
        if !t.is_empty() && seen.insert(t.to_ascii_lowercase()) {
            systems.push(t.to_string());
        }
    }
    systems
}

fn load_workflows_unlocked(root_data_dir: &Path, backup_if_corrupt: bool) -> Vec<CompanyWorkflow> {
    let path = company_workflows_path(root_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return Vec::new();
    };
    let Some(arr) = v["workflows"].as_array() else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return Vec::new();
    };
    arr.iter().filter_map(CompanyWorkflow::from_json).collect()
}

fn save_workflows_unlocked(
    root_data_dir: &Path,
    workflows: &[CompanyWorkflow],
) -> Result<(), (u16, String)> {
    let path = company_workflows_path(root_data_dir);
    let payload = json!({
        "workflows": workflows.iter().map(CompanyWorkflow::to_json).collect::<Vec<_>>(),
    });
    let serialized = serde_json::to_string_pretty(&payload)
        .map_err(|e| (500, format!("serialize company workflows: {e}")))?;
    atomic_write_bytes_with_mode(&path, serialized.as_bytes(), Some(0o600))
        .map_err(|e| (500, format!("save company workflows: {e}")))
}

/// Load all persisted company workflows without role filtering.
pub fn load_workflows(root_data_dir: &Path) -> Vec<CompanyWorkflow> {
    with_workflows_lock(root_data_dir, || {
        load_workflows_unlocked(root_data_dir, false)
    })
}

/// Determine whether a principal with `role` and `allowed_client_ids` may read `wf`.
pub fn can_read_workflow(wf: &CompanyWorkflow, role: Role, allowed_client_ids: &[String]) -> bool {
    can_read_scope(&wf.scope, role, allowed_client_ids)
}

/// List all company workflows visible to `role` and `allowed_client_ids`.
pub fn list_workflows_for(
    root_data_dir: &Path,
    role: Role,
    allowed_client_ids: &[String],
) -> Vec<CompanyWorkflow> {
    load_workflows(root_data_dir)
        .into_iter()
        .filter(|w| can_read_workflow(w, role, allowed_client_ids))
        .collect()
}

pub fn list_workflows_for_person(
    root_data_dir: &Path,
    person_id: &str,
    role_name: &str,
    allowed_client_ids: &[String],
) -> Vec<CompanyWorkflow> {
    load_workflows(root_data_dir)
        .into_iter()
        .filter(|w| {
            can_read_scope_with_org(
                Some(root_data_dir),
                Some(person_id),
                &w.scope,
                role_name,
                allowed_client_ids,
            )
        })
        .collect()
}

/// Fetch one company workflow by `id` if visible to `role` and `allowed_client_ids`.
pub fn get_workflow_for(
    root_data_dir: &Path,
    role: Role,
    allowed_client_ids: &[String],
    id: &str,
) -> Option<CompanyWorkflow> {
    let target = id.trim();
    if target.is_empty() {
        return None;
    }
    load_workflows(root_data_dir)
        .into_iter()
        .find(|w| w.id == target && can_read_workflow(w, role, allowed_client_ids))
}

fn next_workflow_id(existing: &[CompanyWorkflow], name: &str) -> String {
    let base: String = slugify(name).chars().take(36).collect();
    let base = base.trim_matches('-');
    let prefix = if base.is_empty() { "item" } else { base };
    let seq = WORKFLOW_SEQ.fetch_add(1, Ordering::SeqCst);
    let mut id = format!("wf-{prefix}-{seq}");
    while existing.iter().any(|w| w.id == id) {
        let n = WORKFLOW_SEQ.fetch_add(1, Ordering::SeqCst);
        id = format!("wf-{prefix}-{n}");
    }
    id
}

fn norm_key(s: &str) -> String {
    s.to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn save_workflow_inner(
    root_data_dir: &Path,
    person_id: &str,
    args: &Value,
) -> Result<CompanyWorkflow, (u16, String)> {
    let author = person_id.trim();
    if !valid_person_id(author) {
        return Err((400, "invalid author_person_id".to_string()));
    }
    let name_raw = args["name"]
        .as_str()
        .or_else(|| args["title"].as_str())
        .unwrap_or("");
    let name = clean_text(name_raw, 200)?;
    if name.is_empty() {
        return Err((400, "workflow name is required".to_string()));
    }
    let trigger = clean_text(
        args["trigger"]
            .as_str()
            .or_else(|| args["trigger_pattern"].as_str())
            .unwrap_or(""),
        MAX_TEXT_LEN,
    )?;
    let cadence = normalize_cadence(args["cadence"].as_str().unwrap_or(""));
    let steps = parse_steps(&args["steps"])?;
    let handoffs = parse_handoffs(&args["handoffs"])?;
    let systems = merge_systems(clean_str_vec(&args["systems"], 32, 120)?, &steps);
    let minutes_per_run = normalize_minutes(if !args["minutes_per_run"].is_null() {
        &args["minutes_per_run"]
    } else {
        &args["by_hand_minutes"]
    })?;
    let library_tool_id = normalize_tool_id(&args["library_tool_id"])?;
    let state = normalize_state(args["state"].as_str().unwrap_or(""), library_tool_id.is_some())?;
    let source = normalize_source(args["source"].as_str().unwrap_or("told"))?;
    let scope = normalize_scope(args["scope"].as_str().unwrap_or("company"))?;

    let req_id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if valid_entity_id(s) {
                Ok(s.to_string())
            } else {
                Err((
                    400,
                    "invalid workflow id: must be 1..=64 lowercase alphanumeric, '-', or '_'"
                        .to_string(),
                ))
            }
        })
        .transpose()?;

    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let now = now_millis();
        let idx = if let Some(ref rid) = req_id {
            workflows.iter().position(|w| &w.id == rid)
        } else if args["upsert"].as_bool() == Some(true) {
            let key = norm_key(&name);
            workflows.iter().position(|w| norm_key(&w.name) == key)
        } else {
            None
        };

        let saved = if let Some(i) = idx {
            let w = &mut workflows[i];
            w.name = name;
            if !trigger.is_empty() {
                w.trigger = trigger;
            }
            if args["cadence"].is_string() {
                w.cadence = cadence;
            }
            if !steps.is_empty() {
                w.steps = steps;
            }
            if !handoffs.is_empty() {
                w.handoffs = handoffs;
            }
            w.systems = merge_systems(
                if args["systems"].is_array() {
                    systems
                } else {
                    w.systems.clone()
                },
                &w.steps,
            );
            if minutes_per_run.is_some() {
                w.minutes_per_run = minutes_per_run;
            }
            if library_tool_id.is_some() {
                w.library_tool_id = library_tool_id;
            }
            if args["state"].is_string() || w.library_tool_id.is_some() {
                w.state = state;
            }
            if args["source"].is_string() {
                w.source = source;
            }
            if args["scope"].is_string() {
                w.scope = scope;
            }
            w.last_confirmed_ms = now;
            w.updated_ms = now;
            w.clone()
        } else {
            let id = req_id.unwrap_or_else(|| next_workflow_id(&workflows, &name));
            let wf = CompanyWorkflow {
                id,
                name,
                trigger,
                cadence,
                steps,
                handoffs,
                systems,
                minutes_per_run,
                state,
                library_tool_id,
                source,
                scope,
                last_confirmed_ms: now,
                author_person_id: author.to_string(),
                created_ms: now,
                updated_ms: now,
            };
            workflows.push(wf.clone());
            wf
        };

        save_workflows_unlocked(root_data_dir, &workflows)?;
        Ok(saved)
    })
}

/// Save a new (or upsert) shared company workflow (`admin | pm | ae | office` only).
pub fn save_workflow(
    root_data_dir: &Path,
    role: Role,
    person_id: &str,
    args: &Value,
) -> Result<CompanyWorkflow, (u16, String)> {
    if !role.can_manage_clients() {
        return Err((
            403,
            format!(
                "forbidden: role '{}' cannot add or edit company workflows",
                role.as_str()
            ),
        ));
    }
    save_workflow_inner(root_data_dir, person_id, args)
}

/// Update an existing shared company workflow by `id` (`admin | pm | ae | office` only).
pub fn update_workflow(
    root_data_dir: &Path,
    role: Role,
    id: &str,
    args: &Value,
) -> Result<Option<CompanyWorkflow>, (u16, String)> {
    if !role.can_manage_clients() {
        return Err((
            403,
            format!(
                "forbidden: role '{}' cannot update company workflows",
                role.as_str()
            ),
        ));
    }
    let id = id.trim();
    if !valid_entity_id(id) {
        return Ok(None);
    }

    let name = args["name"]
        .as_str()
        .or_else(|| args["title"].as_str())
        .map(|s| clean_text(s, 200))
        .transpose()?;
    if name.as_deref() == Some("") {
        return Err((400, "workflow name cannot be empty".to_string()));
    }
    let trigger = args["trigger"]
        .as_str()
        .or_else(|| args["trigger_pattern"].as_str())
        .map(|s| clean_text(s, MAX_TEXT_LEN))
        .transpose()?;
    let cadence = args["cadence"].as_str().map(normalize_cadence);
    let steps = if args["steps"].is_array() {
        Some(parse_steps(&args["steps"])?)
    } else {
        None
    };
    let handoffs = if args["handoffs"].is_array() {
        Some(parse_handoffs(&args["handoffs"])?)
    } else {
        None
    };
    let systems = if args["systems"].is_array() {
        Some(clean_str_vec(&args["systems"], 32, 120)?)
    } else {
        None
    };
    let minutes_per_run = if !args["minutes_per_run"].is_null() {
        Some(normalize_minutes(&args["minutes_per_run"])?)
    } else if !args["by_hand_minutes"].is_null() {
        Some(normalize_minutes(&args["by_hand_minutes"])?)
    } else {
        None
    };
    let library_tool_id = if args.get("library_tool_id").is_some() {
        Some(normalize_tool_id(&args["library_tool_id"])?)
    } else {
        None
    };
    let state = args["state"]
        .as_str()
        .map(|s| normalize_state(s, false))
        .transpose()?;
    let source = args["source"]
        .as_str()
        .map(normalize_source)
        .transpose()?;
    let scope = args["scope"]
        .as_str()
        .map(normalize_scope)
        .transpose()?;

    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let Some(w) = workflows.iter_mut().find(|w| w.id == id) else {
            return Ok(None);
        };
        if let Some(n) = name {
            w.name = n;
        }
        if let Some(t) = trigger {
            w.trigger = t;
        }
        if let Some(c) = cadence {
            w.cadence = c;
        }
        if let Some(st) = steps {
            w.steps = st;
        }
        if let Some(h) = handoffs {
            w.handoffs = h;
        }
        w.systems = merge_systems(systems.unwrap_or_else(|| w.systems.clone()), &w.steps);
        if let Some(m) = minutes_per_run {
            w.minutes_per_run = m;
        }
        if let Some(tid) = library_tool_id {
            w.library_tool_id = tid;
        }
        if let Some(st) = state {
            w.state = st;
        } else if w.library_tool_id.is_some() && w.state == "manual" {
            w.state = "automated".to_string();
        }
        if let Some(src) = source {
            w.source = src;
        }
        if let Some(sc) = scope {
            w.scope = sc;
        }
        let now = now_millis();
        if args["confirm"].as_bool() == Some(true)
            || args["last_confirmed_ms"].is_u64()
            || !args["steps"].is_null()
        {
            w.last_confirmed_ms = args["last_confirmed_ms"].as_u64().unwrap_or(now);
        }
        w.updated_ms = now;
        let out = w.clone();
        save_workflows_unlocked(root_data_dir, &workflows)?;
        Ok(Some(out))
    })
}

/// Link a library tool to an existing workflow and flip its state (default `"automated"`).
pub fn link_tool(
    root_data_dir: &Path,
    role: Role,
    id: &str,
    tool_id: &str,
    state: Option<&str>,
) -> Result<Option<CompanyWorkflow>, (u16, String)> {
    if !role.can_manage_clients() {
        return Err((
            403,
            format!(
                "forbidden: role '{}' cannot link tools to company workflows",
                role.as_str()
            ),
        ));
    }
    let tid = tool_id.trim();
    if !valid_entity_id(tid) {
        return Err((
            400,
            "invalid library_tool_id: must be 1..=64 lowercase alphanumeric, '-', or '_'"
                .to_string(),
        ));
    }
    let next_state = match state {
        Some(s) if !s.trim().is_empty() => normalize_state(s, true)?,
        _ => "automated".to_string(),
    };
    let id = id.trim();
    if !valid_entity_id(id) {
        return Ok(None);
    }

    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let Some(w) = workflows.iter_mut().find(|w| w.id == id) else {
            return Ok(None);
        };
        w.library_tool_id = Some(tid.to_string());
        w.state = next_state;
        let now = now_millis();
        w.last_confirmed_ms = now;
        w.updated_ms = now;
        let out = w.clone();
        save_workflows_unlocked(root_data_dir, &workflows)?;
        Ok(Some(out))
    })
}

/// Delete a workflow by `id` (`admin | pm | ae | office` only).
pub fn delete_workflow(
    root_data_dir: &Path,
    role: Role,
    id: &str,
) -> Result<bool, (u16, String)> {
    if !role.can_manage_clients() {
        return Err((
            403,
            format!(
                "forbidden: role '{}' cannot delete company workflows",
                role.as_str()
            ),
        ));
    }
    let id = id.trim();
    if !valid_entity_id(id) {
        return Ok(false);
    }
    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let before = workflows.len();
        workflows.retain(|w| w.id != id);
        if workflows.len() == before {
            return Ok(false);
        }
        save_workflows_unlocked(root_data_dir, &workflows)?;
        Ok(true)
    })
}

/// Execute the `workflow` agent tool (`list`, `get`, `save`, `update`, `link_tool`).
pub fn tool(
    root_data_dir: &Path,
    role: Role,
    person_id: &str,
    args: &Value,
) -> Result<String, String> {
    let action = args["action"]
        .as_str()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if args["id"].as_str().is_some_and(|s| !s.trim().is_empty())
                && args["name"].is_null()
                && args["title"].is_null()
                && args["steps"].is_null()
                && args["library_tool_id"].is_null()
            {
                "get".to_string()
            } else if args["name"].is_string() || args["title"].is_string() {
                "save".to_string()
            } else {
                "list".to_string()
            }
        });
    let allowed = allowed_client_ids_for_memory(root_data_dir, person_id, role);
    match action.as_str() {
        "list" => {
            let q = args["query"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            let mut rows: Vec<Value> = list_workflows_for(root_data_dir, role, &allowed)
                .into_iter()
                .map(|w| w.to_json())
                .collect();
            if let Some(q) = q {
                rows.retain(|r| crate::company_db::value_matches_query(r, &q));
            }
            Ok(json!({ "ok": true, "count": rows.len(), "workflows": rows }).to_string())
        }
        "get" => {
            let id = args["id"]
                .as_str()
                .ok_or("workflow get needs args.id")?;
            let wf = get_workflow_for(root_data_dir, role, &allowed, id)
                .ok_or_else(|| format!("workflow '{id}' not found or not accessible"))?;
            Ok(json!({ "ok": true, "workflow": wf.to_json() }).to_string())
        }
        "save" => {
            let wf = save_workflow(root_data_dir, role, person_id, args)
                .map_err(|(_, m)| m)?;
            Ok(json!({ "ok": true, "workflow": wf.to_json() }).to_string())
        }
        "tell" => {
            let wf = tell_workflow(root_data_dir, role, person_id, args)
                .map_err(|(_, m)| m)?;
            Ok(json!({ "ok": true, "workflow": wf.to_json() }).to_string())
        }
        "update" => {
            let id = args["id"]
                .as_str()
                .ok_or("workflow update needs args.id")?;
            let wf = update_workflow(root_data_dir, role, id, args)
                .map_err(|(_, m)| m)?
                .ok_or_else(|| format!("workflow '{id}' not found"))?;
            Ok(json!({ "ok": true, "workflow": wf.to_json() }).to_string())
        }
        "link_tool" => {
            let id = args["id"]
                .as_str()
                .ok_or("workflow link_tool needs args.id")?;
            let tool_id = args["library_tool_id"]
                .as_str()
                .or_else(|| args["tool_id"].as_str())
                .or_else(|| args["tool"].as_str())
                .ok_or("workflow link_tool needs args.library_tool_id")?;
            let wf = link_tool(root_data_dir, role, id, tool_id, args["state"].as_str())
                .map_err(|(_, m)| m)?
                .ok_or_else(|| format!("workflow '{id}' not found"))?;
            Ok(json!({ "ok": true, "workflow": wf.to_json() }).to_string())
        }
        "complete_step" => {
            let id = args["id"]
                .as_str()
                .ok_or("workflow complete_step needs args.id")?;
            let step = args["step"]
                .as_str()
                .or_else(|| args["step_id"].as_str())
                .unwrap_or("1");
            let summary = args["summary"]
                .as_str()
                .or_else(|| args["output"].as_str())
                .unwrap_or("step completed");
            let run_id = args["run_id"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("wfstep-{}", now_millis()));
            let ev = complete_workflow_step(root_data_dir, id, step, &run_id, person_id, summary)?;
            Ok(json!({ "ok": true, "workflow_id": id, "step": step, "signal_event": ev.map(|e| e.to_json()) }).to_string())
        }
        other => Err(format!(
            "unknown workflow action '{other}': expected list, get, save, tell, update, link_tool, or complete_step"
        )),
    }
}

/// Mark a workflow step complete and emit a `workflow_step_done` runtime signal.
pub fn complete_workflow_step(
    root_data_dir: &Path,
    workflow_id: &str,
    step_id: &str,
    run_id: &str,
    actor_id: &str,
    summary: &str,
) -> Result<Option<crate::signal_triggers::SignalEvent>, String> {
    let workflows = load_workflows(root_data_dir);
    let wf_low = workflow_id.trim().to_ascii_lowercase();
    let wf = workflows
        .iter()
        .find(|w| {
            w.id.eq_ignore_ascii_case(workflow_id)
                || w.name.eq_ignore_ascii_case(workflow_id)
                || slugify(&w.name) == wf_low
        })
        .ok_or_else(|| format!("workflow '{workflow_id}' not found"))?;
    let saved = crate::load_saved_model_config(root_data_dir);
    let root_cfg = crate::Config {
        data_dir: root_data_dir.to_path_buf(),
        workspace_dir: root_data_dir.join("workspace"),
        memory_path: root_data_dir.join("memory.md"),
        model_base_url: saved
            .as_ref()
            .map(|s| s.model_base_url.clone())
            .or_else(|| std::env::var("ERGON_MODEL_BASE_URL").ok())
            .unwrap_or_default(),
        model_id: saved
            .as_ref()
            .map(|s| s.model_id.clone())
            .or_else(|| std::env::var("ERGON_MODEL_ID").ok())
            .unwrap_or_default(),
        api_key: saved
            .and_then(|s| s.api_key)
            .or_else(|| std::env::var("ERGON_MODEL_API_KEY").ok()),
    };
    let lib = std::sync::Arc::new(std::sync::Mutex::new(crate::library::Library::load(root_data_dir)));
    Ok(crate::signal_triggers::emit_for_workflow_step_done(
        &root_cfg,
        &lib,
        &wf.id,
        step_id,
        run_id,
        actor_id,
        summary,
        true,
    ))
}

/// Save a paper, phone, or employee-told workflow (`source: "told"`, `state: "manual"`).
/// Available to every signed-in employee for company or own-role workflows.
pub fn tell_workflow(
    root_data_dir: &Path,
    role: Role,
    person_id: &str,
    args: &Value,
) -> Result<CompanyWorkflow, (u16, String)> {
    let mut normalized = args.clone();
    if !normalized.is_object() {
        normalized = json!({});
    }
    let scope = normalized["scope"].as_str().unwrap_or("company").trim().to_ascii_lowercase();
    if !role.can_manage_clients() {
        let own_role = format!("role:{}", role.as_str());
        if !scope.is_empty() && scope != "company" && scope != own_role {
            return Err((
                403,
                format!(
                    "forbidden: role '{}' can only record company or {} workflows",
                    role.as_str(),
                    own_role
                ),
            ));
        }
    }
    normalized["source"] = json!("told");
    if normalized["state"].is_null() || !role.can_manage_clients() {
        normalized["state"] = json!("manual");
    }
    if normalized["upsert"].is_null() {
        normalized["upsert"] = json!(true);
    }
    save_workflow_inner(root_data_dir, person_id, &normalized)
}

fn parse_minutes_from_text(text: &str) -> Option<f64> {
    let low = text.to_ascii_lowercase();
    let words: Vec<&str> = low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    for pair in words.windows(2) {
        if matches!(pair[1], "min" | "mins" | "minute" | "minutes") {
            if let Ok(n) = pair[0].parse::<f64>() {
                if (1.0..=1440.0).contains(&n) {
                    return Some(n);
                }
            }
        }
        if matches!(pair[1], "hr" | "hrs" | "hour" | "hours") {
            if let Ok(n) = pair[0].parse::<f64>() {
                let mins = n * 60.0;
                if (1.0..=1440.0).contains(&mins) {
                    return Some(mins);
                }
            }
        }
    }
    None
}

fn infer_cadence_from_text(text: &str) -> &'static str {
    let low = text.to_ascii_lowercase();
    if ["every day", "everyday", "daily", "each morning", "each day", "weekday"]
        .iter()
        .any(|k| low.contains(k))
    {
        "day"
    } else if ["every week", "weekly", "each week", "every monday", "every tuesday", "every wednesday", "every thursday", "every friday"]
        .iter()
        .any(|k| low.contains(k))
    {
        "week"
    } else if ["every month", "monthly", "each month"].iter().any(|k| low.contains(k)) {
        "month"
    } else {
        "irregular"
    }
}

/// Intake a paper/scan photo (via `ocr.rs`) or phone-told step into `company/workflows.json`
/// with `source: "told"` and `state: "manual"`.
pub fn intake_paper_or_phone(
    root_data_dir: &Path,
    person_cfg: &crate::Config,
    role: Role,
    person: &crate::Person,
    args: &Value,
) -> Result<CompanyWorkflow, (u16, String)> {
    let file_rel = args["file"]
        .as_str()
        .or_else(|| args["path"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ocr_text = match file_rel {
        Some(rel) => {
            let full = crate::tools::sandbox_path(&person_cfg.workspace_dir, rel)
                .map_err(|e| (400, e))?;
            if !full.is_file() {
                return Err((404, format!("scan file '{rel}' not found in workspace")));
            }
            match crate::ocr::extract_text_with_fallback(&full) {
                Ok(t) => Some(t),
                Err(e) => {
                    if args["note"].as_str().or_else(|| args["description"].as_str()).is_some() {
                        None
                    } else {
                        return Err((400, format!("could not read scan '{rel}': {e}")));
                    }
                }
            }
        }
        None => None,
    };

    let note = args["note"]
        .as_str()
        .or_else(|| args["description"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let combined = [ocr_text.as_deref(), note].into_iter().flatten().collect::<Vec<_>>().join("\n");
    let lines: Vec<String> = combined
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect();

    let name = args["name"]
        .as_str()
        .or_else(|| args["title"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| lines.first().cloned())
        .or_else(|| file_rel.map(|f| f.rsplit('/').next().unwrap_or(f).to_string()))
        .ok_or((400, "workflow name, note, or scan file is required".to_string()))?;

    let owner_label = if person.name.trim().is_empty() {
        person.id.clone()
    } else {
        person.name.clone()
    };

    let steps = if args["steps"].is_array() && !args["steps"].as_array().unwrap().is_empty() {
        args["steps"].clone()
    } else {
        let mut parsed_steps: Vec<Value> = Vec::new();
        for l in &lines {
            let low = l.to_ascii_lowercase();
            if low.starts_with("owner:") || low.starts_with("time by hand:") {
                continue;
            }
            if parsed_steps.is_empty() && l == &name && lines.len() > 1 {
                continue;
            }
            let tool = if file_rel.is_some() && low.contains("paper") {
                "Paper scan"
            } else if low.contains("phone") || low.contains("call") {
                "Phone"
            } else {
                "Manual"
            };
            parsed_steps.push(json!({
                "order": parsed_steps.len() + 1,
                "owner": owner_label,
                "tool_or_app": tool,
                "action": l,
                "evidence_ids": file_rel.map(|f| vec![f.to_string()]).unwrap_or_default(),
            }));
        }
        if parsed_steps.is_empty() {
            parsed_steps.push(json!({
                "order": 1,
                "owner": owner_label,
                "tool_or_app": if file_rel.is_some() { "Paper scan" } else { "Phone" },
                "action": name,
                "evidence_ids": file_rel.map(|f| vec![f.to_string()]).unwrap_or_default(),
            }));
        }
        Value::Array(parsed_steps)
    };

    let cadence = args["cadence"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| infer_cadence_from_text(&combined));
    let minutes = normalize_minutes(&args["minutes_per_run"])?
        .or_else(|| parse_minutes_from_text(&combined));

    let mut payload = json!({
        "name": name,
        "cadence": cadence,
        "steps": steps,
        "handoffs": args["handoffs"],
        "systems": args["systems"],
        "source": "told",
        "state": "manual",
        "scope": args["scope"].as_str().unwrap_or("company"),
        "upsert": true,
    });
    if let Some(m) = minutes {
        payload["minutes_per_run"] = json!(m);
    }
    tell_workflow(root_data_dir, role, &person.id, &payload)
}

// ---------- First-sign-in employee onboarding interview ----------

pub fn interview_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("first_sign_in_interview.json")
}

/// Short onboarding questions reusing `learn_task` cadence and by-hand time framing.
pub fn interview_questions() -> Vec<Value> {
    vec![
        json!({
            "id": "daily_work",
            "question": "What do you do every day or every week, and roughly how many minutes does it take by hand?",
            "reuses": "learn_task",
        }),
        json!({
            "id": "waits_on",
            "question": "What do you wait on others for, or hand off to someone else?",
            "reuses": "learn_task",
        }),
        json!({
            "id": "paper_or_phone",
            "question": "What stays on paper, phone calls, or manual spreadsheets?",
            "reuses": "learn_task",
        }),
    ]
}

pub fn load_interview_record(person_data_dir: &Path) -> Value {
    std::fs::read_to_string(interview_path(person_data_dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .unwrap_or_else(|| json!({ "status": "pending" }))
}

pub fn is_interview_pending(person_data_dir: &Path) -> bool {
    load_interview_record(person_data_dir)["status"]
        .as_str()
        .unwrap_or("pending")
        == "pending"
}

pub fn mark_interview_completed(person_data_dir: &Path, workflow_ids: &[String], answers: Option<&Value>) {
    if let Some(parent) = interview_path(person_data_dir).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut rec = load_interview_record(person_data_dir);
    rec["status"] = json!("completed");
    rec["completed_ms"] = json!(now_millis());
    if let Some(ans) = answers {
        rec["answers"] = ans.clone();
    }
    let mut ids: Vec<String> = rec["workflow_ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();
    for id in workflow_ids {
        if !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    rec["workflow_ids"] = json!(ids);
    if let Ok(bytes) = serde_json::to_vec_pretty(&rec) {
        let _ = atomic_write_bytes_with_mode(&interview_path(person_data_dir), &bytes, Some(0o600));
    }
}

pub fn get_interview_status(person_data_dir: &Path, person: &crate::Person) -> Value {
    let rec = load_interview_record(person_data_dir);
    let status = rec["status"].as_str().unwrap_or("pending");
    json!({
        "ok": true,
        "needed": status == "pending",
        "status": status,
        "person_id": person.id,
        "person_name": person.name,
        "role": person.role,
        "questions": interview_questions(),
        "workflow_ids": rec["workflow_ids"].as_array().cloned().unwrap_or_default(),
        "completed_ms": rec["completed_ms"],
    })
}

pub fn submit_interview(
    root_data_dir: &Path,
    person_data_dir: &Path,
    role: Role,
    person: &crate::Person,
    payload: &Value,
) -> Result<Value, (u16, String)> {
    let ans = if payload["answers"].is_object() {
        &payload["answers"]
    } else {
        payload
    };
    let owner_label = if person.name.trim().is_empty() {
        person.id.clone()
    } else {
        person.name.clone()
    };
    let mut saved: Vec<CompanyWorkflow> = Vec::new();

    if let Some(arr) = payload["workflows"].as_array() {
        for item in arr {
            let wf = tell_workflow(root_data_dir, role, &person.id, item)?;
            saved.push(wf);
        }
    } else {
        let daily = ans["daily_work"]
            .as_str()
            .or_else(|| ans["what_you_do"].as_str())
            .unwrap_or("")
            .trim();
        let waits_on = ans["waits_on"]
            .as_str()
            .or_else(|| ans["handoffs"].as_str())
            .unwrap_or("")
            .trim();
        let paper = ans["paper_or_phone"]
            .as_str()
            .or_else(|| ans["paper"].as_str())
            .unwrap_or("")
            .trim();

        if daily.is_empty() && paper.is_empty() {
            return Err((
                400,
                "please answer what you do every day or what stays on paper/phone".to_string(),
            ));
        }

        let explicit_mins = match normalize_minutes(&ans["minutes_per_run"])? {
            Some(m) => Some(m),
            None => normalize_minutes(&payload["minutes_per_run"])?,
        };
        let explicit_cadence = ans["cadence"]
            .as_str()
            .or_else(|| payload["cadence"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let handoffs = if waits_on.is_empty() {
            json!([])
        } else {
            json!([{ "to": waits_on, "condition": "waiting on / handoff from onboarding interview" }])
        };

        if !daily.is_empty() {
            let cad = explicit_cadence.unwrap_or_else(|| infer_cadence_from_text(daily));
            let mins = explicit_mins.or_else(|| parse_minutes_from_text(daily));
            let mut body = json!({
                "name": truncate(daily, 90),
                "cadence": cad,
                "steps": [{
                    "order": 1,
                    "owner": owner_label,
                    "tool_or_app": "Daily work",
                    "action": daily,
                }],
                "handoffs": handoffs,
                "source": "told",
                "state": "manual",
                "scope": "company",
                "upsert": true,
            });
            if let Some(m) = mins {
                body["minutes_per_run"] = json!(m);
            }
            saved.push(tell_workflow(root_data_dir, role, &person.id, &body)?);
        }

        if !paper.is_empty() {
            let cad = explicit_cadence.unwrap_or_else(|| infer_cadence_from_text(paper));
            let mins = parse_minutes_from_text(paper).or(if daily.is_empty() { explicit_mins } else { None });
            let tool = if paper.to_ascii_lowercase().contains("phone") || paper.to_ascii_lowercase().contains("call") {
                "Phone"
            } else {
                "Paper"
            };
            let mut body = json!({
                "name": truncate(paper, 90),
                "cadence": cad,
                "steps": [{
                    "order": 1,
                    "owner": owner_label,
                    "tool_or_app": tool,
                    "action": paper,
                }],
                "handoffs": if daily.is_empty() { handoffs } else { json!([]) },
                "source": "told",
                "state": "manual",
                "scope": "company",
                "upsert": true,
            });
            if let Some(m) = mins {
                body["minutes_per_run"] = json!(m);
            }
            saved.push(tell_workflow(root_data_dir, role, &person.id, &body)?);
        }
    }

    let ids: Vec<String> = saved.iter().map(|w| w.id.clone()).collect();
    mark_interview_completed(person_data_dir, &ids, Some(ans));
    Ok(json!({
        "ok": true,
        "status": "completed",
        "count": saved.len(),
        "workflows": saved.iter().map(CompanyWorkflow::to_json).collect::<Vec<_>>(),
    }))
}

/// Build the `company/workflows.json` payload for `company_map::draft`, replacing earlier
/// `source == "mapped"` workflows while preserving taught/noticed/imported/told workflows.
pub fn workflows_json_for_map_draft(root_data_dir: &Path, map: &Value, now: u64) -> Value {
    let mut workflows: Vec<CompanyWorkflow> = load_workflows(root_data_dir)
        .into_iter()
        .filter(|w| w.source != "mapped")
        .collect();
    let top_edges = map["handoffs"].as_array().cloned().unwrap_or_default();

    for (idx, mw) in map["workflows"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Ok(name) = clean_text(mw["name"].as_str().unwrap_or(""), 200) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        let Ok(steps) = parse_steps(&mw["steps"]) else {
            continue;
        };
        if steps.is_empty() {
            continue;
        }
        let mut handoffs = parse_handoffs(&mw["handoffs"]).unwrap_or_default();
        let wf_key = norm_key(&name);
        let step_owners: BTreeSet<String> = steps
            .iter()
            .map(|s| norm_key(&s.owner))
            .filter(|o| !o.is_empty())
            .collect();
        for edge in &top_edges {
            let from_key = norm_key(edge["from"].as_str().unwrap_or(""));
            if from_key.is_empty()
                || (from_key != wf_key && !step_owners.contains(&from_key))
            {
                continue;
            }
            if let Ok(Some(h)) = WorkflowHandoff::from_json(edge) {
                if !handoffs
                    .iter()
                    .any(|e| norm_key(&e.to) == norm_key(&h.to) && e.condition == h.condition)
                {
                    handoffs.push(h);
                }
            }
        }
        let systems = merge_systems(
            clean_str_vec(&mw["systems"], 32, 120).unwrap_or_default(),
            &steps,
        );
        let slug = slugify(&name);
        let base = if slug.is_empty() {
            format!("map-{idx}")
        } else {
            slug.chars().take(48).collect()
        };
        let id = format!("wf-map-{base}");
        workflows.retain(|w| w.id != id && norm_key(&w.name) != wf_key);
        workflows.push(CompanyWorkflow {
            id,
            name,
            trigger: clean_text(mw["trigger"].as_str().unwrap_or(""), MAX_TEXT_LEN)
                .unwrap_or_default(),
            cadence: normalize_cadence(mw["cadence"].as_str().unwrap_or("")),
            steps,
            handoffs,
            systems,
            minutes_per_run: None,
            state: "manual".to_string(),
            library_tool_id: None,
            source: "mapped".to_string(),
            scope: "company".to_string(),
            last_confirmed_ms: now,
            author_person_id: "default".to_string(),
            created_ms: now,
            updated_ms: now,
        });
    }

    json!({
        "workflows": workflows.iter().map(CompanyWorkflow::to_json).collect::<Vec<_>>(),
    })
}

/// Record or update a workflow taught via `learn_task` (interview or recorded video).
#[allow(clippy::too_many_arguments)]
pub fn record_taught_workflow(
    root_data_dir: &Path,
    person_id: &str,
    task: &str,
    video: Option<&str>,
    url: Option<&str>,
    steps_raw: &[String],
    minutes_per_run: Option<f64>,
    library_tool_id: Option<&str>,
) -> Result<CompanyWorkflow, (u16, String)> {
    let name = clean_text(task, 200)?;
    if name.is_empty() {
        return Err((400, "task is required".to_string()));
    }
    let tool_app = url
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .or_else(|| video.map(str::trim).filter(|v| !v.is_empty()))
        .unwrap_or("");
    let steps_json: Vec<Value> = if steps_raw.is_empty() {
        vec![json!({
            "order": 1,
            "owner": person_id,
            "tool_or_app": tool_app,
            "input": video.unwrap_or(""),
            "output": "",
            "action": name,
        })]
    } else {
        steps_raw
            .iter()
            .enumerate()
            .map(|(i, s)| {
                json!({
                    "order": i + 1,
                    "owner": person_id,
                    "tool_or_app": tool_app,
                    "action": s,
                })
            })
            .collect()
    };

    let mut payload = json!({
        "upsert": true,
        "name": name,
        "steps": steps_json,
        "source": "taught",
        "scope": "company",
        "state": if library_tool_id.is_some() { "automated" } else { "manual" },
    });
    if let Some(m) = minutes_per_run {
        payload["minutes_per_run"] = json!(m);
    }
    if let Some(tid) = library_tool_id {
        payload["library_tool_id"] = json!(tid);
    }
    save_workflow_inner(root_data_dir, person_id, &payload)
}

fn token_overlap(a: &str, b: &str) -> usize {
    let wa: BTreeSet<String> = norm_key(a)
        .split_whitespace()
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect();
    let wb: BTreeSet<String> = norm_key(b)
        .split_whitespace()
        .filter(|w| w.len() > 2)
        .map(String::from)
        .collect();
    wa.intersection(&wb).count()
}

/// Link a newly built/approved library tool to any matching workflow (or create one when
/// `is_noticed` is true) and mark it `"automated"`.
pub fn link_built_tool(
    root_data_dir: &Path,
    item: &LibraryItem,
    is_noticed: bool,
    minutes_per_run: Option<f64>,
) -> Result<Option<CompanyWorkflow>, (u16, String)> {
    let tool_key = norm_key(&item.name);
    let tool_desc = format!("{} {}", item.name, item.description);
    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let now = now_millis();

        let matched_idx = workflows
            .iter()
            .position(|w| w.library_tool_id.as_deref() == Some(item.id.as_str()))
            .or_else(|| {
                workflows
                    .iter()
                    .position(|w| norm_key(&w.name) == tool_key || slugify(&w.name) == item.id)
            })
            .or_else(|| {
                workflows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, w)| {
                        let hay = format!(
                            "{} {} {}",
                            w.name,
                            w.trigger,
                            w.steps
                                .iter()
                                .map(|s| format!("{} {} {}", s.action, s.input, s.output))
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        let hits = token_overlap(&tool_desc, &hay);
                        if hits >= 2 { Some((i, hits)) } else { None }
                    })
                    .max_by_key(|(_, hits)| *hits)
                    .map(|(i, _)| i)
            });

        if let Some(idx) = matched_idx {
            let w = &mut workflows[idx];
            w.state = "automated".to_string();
            w.library_tool_id = Some(item.id.clone());
            if is_noticed {
                w.source = "noticed".to_string();
            }
            if let Some(m) = minutes_per_run {
                w.minutes_per_run = Some(m);
            }
            if !w.systems.iter().any(|s| s == &item.id) {
                w.systems.push(item.id.clone());
            }
            w.last_confirmed_ms = now;
            w.updated_ms = now;
            let out = w.clone();
            save_workflows_unlocked(root_data_dir, &workflows)?;
            return Ok(Some(out));
        }

        if !is_noticed {
            return Ok(None);
        }

        let name = clean_text(&item.name, 200)?;
        let action = clean_text(&item.description, MAX_TEXT_LEN).unwrap_or_default();
        let wf = CompanyWorkflow {
            id: next_workflow_id(&workflows, &name),
            name,
            trigger: String::new(),
            cadence: "irregular".to_string(),
            steps: vec![WorkflowStep {
                order: 1,
                owner: item.author.clone(),
                tool_or_app: item.id.clone(),
                input: String::new(),
                output: String::new(),
                action: if action.is_empty() {
                    item.name.clone()
                } else {
                    action
                },
                evidence_ids: Vec::new(),
            }],
            handoffs: Vec::new(),
            systems: vec![item.id.clone()],
            minutes_per_run,
            state: "automated".to_string(),
            library_tool_id: Some(item.id.clone()),
            source: "noticed".to_string(),
            scope: "company".to_string(),
            last_confirmed_ms: now,
            author_person_id: if valid_person_id(&item.author) {
                item.author.clone()
            } else {
                "default".to_string()
            },
            created_ms: now,
            updated_ms: now,
        };
        workflows.push(wf.clone());
        save_workflows_unlocked(root_data_dir, &workflows)?;
        Ok(Some(wf))
    })
}

/// Update `minutes_per_run` on any workflow linked to `tool_id` when `by_hand_time` is recorded.
pub fn set_minutes_by_tool(root_data_dir: &Path, tool_id: &str, minutes: f64) {
    if !(1.0..=1440.0).contains(&minutes) {
        return;
    }
    with_workflows_lock(root_data_dir, || {
        let mut workflows = load_workflows_unlocked(root_data_dir, true);
        let mut changed = false;
        let now = now_millis();
        for w in workflows
            .iter_mut()
            .filter(|w| w.library_tool_id.as_deref() == Some(tool_id))
        {
            w.minutes_per_run = Some(minutes);
            w.updated_ms = now;
            changed = true;
        }
        if changed {
            let _ = save_workflows_unlocked(root_data_dir, &workflows);
        }
    });
}

/// Mirror a legacy `record_workflow` call into `company/workflows.json` when permitted.
pub fn upsert_from_legacy_record(
    root_data_dir: &Path,
    role: Role,
    person_id: &str,
    args: &Value,
) -> Result<(), (u16, String)> {
    if !role.can_manage_clients() {
        return Ok(());
    }
    let mut normalized = args.clone();
    if normalized["name"].is_null() {
        normalized["name"] = normalized["title"].clone();
    }
    if normalized["trigger"].is_null() {
        normalized["trigger"] = normalized["trigger_pattern"].clone();
    }
    normalized["upsert"] = json!(true);
    if normalized["source"].is_null() {
        normalized["source"] = json!("told");
    }
    save_workflow_inner(root_data_dir, person_id, &normalized).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_root(label: &str) -> PathBuf {
        let id = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "ergon-company-workflows-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn workflow_crud_scope_and_secret_guards() {
        let root = temp_root("crud");
        let err = save_workflow(&root, Role::Installer, "bob", &json!({"name": "Install"})).unwrap_err();
        assert_eq!(err.0, 403);

        let err = save_workflow(
            &root,
            Role::Admin,
            "alice",
            &json!({"name": "Leak", "trigger": "sk-secret123"}),
        )
        .unwrap_err();
        assert_eq!(err.0, 400);

        let wf = save_workflow(
            &root,
            Role::Pm,
            "alice",
            &json!({
                "name": "Patient Check",
                "trigger": "Every afternoon",
                "cadence": "daily",
                "steps": [
                    {"order": 1, "owner": "Office manager", "tool_or_app": "Dentrix", "input": "schedule", "output": "unconfirmed list", "action": "Export unconfirmed", "evidence_ids": ["m1"]}
                ],
                "handoffs": [{"to": "Front desk", "condition": "after export", "evidence_ids": ["m2"]}],
                "minutes_per_run": 15,
                "source": "mapped",
                "scope": "company"
            }),
        )
        .unwrap();
        assert_eq!(wf.cadence, "day");
        assert_eq!(wf.systems, vec!["Dentrix"]);
        assert_eq!(wf.minutes_per_run, Some(15.0));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(company_workflows_path(&root))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let wf_client = save_workflow(
            &root,
            Role::Ae,
            "alice",
            &json!({"name": "Acme Quote", "scope": "client:acme"}),
        )
        .unwrap();
        assert!(!can_read_workflow(&wf_client, Role::Installer, &[]));
        assert!(!can_read_workflow(&wf_client, Role::Pm, &["other".into()]));
        assert!(can_read_workflow(&wf_client, Role::Pm, &["acme".into()]));

        let linked = link_tool(&root, Role::Pm, &wf.id, "patient-check-tool", None)
            .unwrap()
            .unwrap();
        assert_eq!(linked.state, "automated");
        assert_eq!(linked.library_tool_id.as_deref(), Some("patient-check-tool"));

        assert!(delete_workflow(&root, Role::Pm, &wf.id).unwrap());
        assert!(!delete_workflow(&root, Role::Pm, &wf.id).unwrap());
        let _ = std::fs::remove_dir_all(&root);
    }
}
