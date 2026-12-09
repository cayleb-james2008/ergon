//! Agent-to-agent handoff (`hand_off` tool and single company routing store).
//!
//! Persists an audit trail in `<root_data_dir>/company/handoffs.json` (`0600`,
//! atomic write, file-locked), visible strictly to sender, recipient, and admins.
//! Every handoff executes strictly under the **recipient's** `Config`, role,
//! workspace, and `decisions.json` (never the sender's permissions or private
//! `memory.md`), staging only explicitly attached & sender-authorized refs.

use crate::auth::{self, AuthStore, Role};
use crate::records::{self, now_millis};
use crate::tools::{
    active_isolation_scope, atomic_write_bytes_with_mode, check_engagement_path_allowed,
    sandbox_path_resolving, ToolCtx,
};
use crate::{backup_corrupt, company_db, library, shared_files, tripwire, valid_person_id, Config, PeopleState, Person, Store};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_HOPS: u32 = 6;
pub const RATE_LIMIT_WINDOW_MS: u64 = 60_000;
pub const RATE_LIMIT_MAX_PER_PAIR: usize = 5;

static HANDOFF_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug)]
struct ActiveHandoffCtx {
    handoff_id: String,
    root_handoff_id: String,
    hop_count: u32,
    chain: Vec<String>,
    parent_override: Option<String>,
}

thread_local! {
    static HANDOFF_CTX: RefCell<Option<ActiveHandoffCtx>> = const { RefCell::new(None) };
}

struct HandoffCtxGuard {
    prev: Option<ActiveHandoffCtx>,
}

impl HandoffCtxGuard {
    fn enter(ctx: ActiveHandoffCtx) -> Self {
        let prev = HANDOFF_CTX.with(|c| c.replace(Some(ctx)));
        Self { prev }
    }
}

impl Drop for HandoffCtxGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        HANDOFF_CTX.with(|c| {
            *c.borrow_mut() = prev;
        });
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandoffAttachment {
    pub ref_id: String,
    pub kind: String,
    pub staged_path: String,
    pub bytes_len: usize,
}

impl HandoffAttachment {
    pub fn to_json(&self) -> Value {
        json!({
            "ref_id": self.ref_id,
            "kind": self.kind,
            "staged_path": self.staged_path,
            "bytes_len": self.bytes_len,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            ref_id: v["ref_id"].as_str()?.to_string(),
            kind: v["kind"].as_str().unwrap_or("workspace_file").to_string(),
            staged_path: v["staged_path"].as_str()?.to_string(),
            bytes_len: v["bytes_len"].as_u64().unwrap_or(0) as usize,
        })
    }
}

#[derive(Clone, Debug)]
pub struct HandoffRecord {
    pub id: String,
    pub kind: String, // "agent_handoff" | "mail_route"
    pub ts_ms: u64,
    pub updated_ms: u64,
    pub from_person_id: String,
    pub from_thread_id: String,
    pub to_person_id: String,
    pub to_spec: String,
    pub task: String,
    pub task_sig: String,
    pub attachments: Vec<HandoffAttachment>,
    pub wants_answer: bool,
    pub hop_count: u32,
    pub chain: Vec<String>,
    pub root_handoff_id: String,
    pub parent_handoff_id: Option<String>,
    pub status: String, // "running" | "waiting_approval" | "completed" | "denied" | "failed" | "blocked"
    pub recipient_thread_id: Option<String>,
    pub decision_id: Option<String>,
    pub answer: Option<String>,
    pub answer_delivered: bool,
    pub error: Option<String>,
    pub meta: Value,
}

impl HandoffRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind,
            "ts_ms": self.ts_ms,
            "updated_ms": self.updated_ms,
            "from_person_id": self.from_person_id,
            "from_thread_id": self.from_thread_id,
            "to_person_id": self.to_person_id,
            "to_spec": self.to_spec,
            "task": self.task,
            "task_sig": self.task_sig,
            "attachments": self.attachments.iter().map(HandoffAttachment::to_json).collect::<Vec<_>>(),
            "wants_answer": self.wants_answer,
            "hop_count": self.hop_count,
            "chain": self.chain,
            "root_handoff_id": self.root_handoff_id,
            "parent_handoff_id": self.parent_handoff_id,
            "status": self.status,
            "recipient_thread_id": self.recipient_thread_id,
            "decision_id": self.decision_id,
            "answer": self.answer,
            "answer_delivered": self.answer_delivered,
            "error": self.error,
            "meta": self.meta,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.to_string();
        let attachments = v["attachments"]
            .as_array()
            .map(|a| a.iter().filter_map(HandoffAttachment::from_json).collect())
            .unwrap_or_default();
        let chain = v["chain"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        Some(Self {
            id: id.clone(),
            kind: v["kind"].as_str().unwrap_or("agent_handoff").to_string(),
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
            from_person_id: v["from_person_id"].as_str().unwrap_or("").to_string(),
            from_thread_id: v["from_thread_id"].as_str().unwrap_or("").to_string(),
            to_person_id: v["to_person_id"].as_str().unwrap_or("").to_string(),
            to_spec: v["to_spec"].as_str().unwrap_or("").to_string(),
            task: v["task"].as_str().unwrap_or("").to_string(),
            task_sig: v["task_sig"].as_str().unwrap_or("").to_string(),
            attachments,
            wants_answer: v["wants_answer"].as_bool().unwrap_or(true),
            hop_count: v["hop_count"].as_u64().unwrap_or(1) as u32,
            chain,
            root_handoff_id: v["root_handoff_id"].as_str().unwrap_or(&id).to_string(),
            parent_handoff_id: v["parent_handoff_id"].as_str().map(str::to_string),
            status: v["status"].as_str().unwrap_or("running").to_string(),
            recipient_thread_id: v["recipient_thread_id"].as_str().map(str::to_string),
            decision_id: v["decision_id"].as_str().map(str::to_string),
            answer: v["answer"].as_str().map(str::to_string),
            answer_delivered: v["answer_delivered"].as_bool().unwrap_or(false),
            error: v["error"].as_str().map(str::to_string),
            meta: v.get("meta").cloned().unwrap_or_else(|| json!({})),
        })
    }
}

pub fn handoffs_path(root_data_dir: &Path) -> PathBuf {
    company_db::company_dir(root_data_dir).join("handoffs.json")
}

fn load_unlocked(root_data_dir: &Path, backup_if_corrupt: bool) -> Vec<HandoffRecord> {
    let path = handoffs_path(root_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return Vec::new();
    };
    let Some(arr) = v["handoffs"].as_array() else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return Vec::new();
    };
    arr.iter().filter_map(HandoffRecord::from_json).collect()
}

fn save_unlocked(root_data_dir: &Path, items: &[HandoffRecord]) -> Result<(), String> {
    let path = handoffs_path(root_data_dir);
    let payload = json!({ "handoffs": items.iter().map(HandoffRecord::to_json).collect::<Vec<_>>() });
    let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| format!("serialize handoffs: {e}"))?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600))
        .map_err(|e| format!("save handoffs.json: {e}"))
}

pub fn load_handoffs(root_data_dir: &Path) -> Vec<HandoffRecord> {
    lock_file!(handoffs_path(root_data_dir));
    load_unlocked(root_data_dir, false)
}

fn mutate_handoffs<T>(
    root_data_dir: &Path,
    f: impl FnOnce(&mut Vec<HandoffRecord>) -> Result<T, String>,
) -> Result<T, String> {
    lock_file!(handoffs_path(root_data_dir));
    let mut items = load_unlocked(root_data_dir, true);
    let out = f(&mut items)?;
    save_unlocked(root_data_dir, &items)?;
    Ok(out)
}

fn next_handoff_id() -> String {
    let ts = now_millis();
    let seq = HANDOFF_SEQ.fetch_add(1, Ordering::SeqCst);
    format!("ho-{ts}-{seq}")
}

fn normalize_task_sig(task: &str) -> String {
    task.split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect::<Vec<_>>()
        .join(" ")
}

fn root_config(root_data_dir: &Path, fallback_cfg: &Config) -> Config {
    let saved = crate::load_saved_model_config(root_data_dir);
    Config {
        data_dir: root_data_dir.to_path_buf(),
        workspace_dir: root_data_dir.join("workspace"),
        memory_path: root_data_dir.join("memory.md"),
        model_base_url: saved
            .as_ref()
            .map(|s| s.model_base_url.clone())
            .unwrap_or_else(|| fallback_cfg.model_base_url.clone()),
        model_id: saved
            .as_ref()
            .map(|s| s.model_id.clone())
            .unwrap_or_else(|| fallback_cfg.model_id.clone()),
        api_key: saved
            .and_then(|s| s.api_key)
            .or_else(|| fallback_cfg.api_key.clone()),
    }
}

fn recipient_config(root_cfg: &Config, recipient: &Person) -> Config {
    let mut cfg = root_cfg.person_config(recipient);
    if let Some(ov) = crate::load_person_model_override(&cfg.data_dir) {
        if let Some(base) = ov.model_base_url {
            cfg.model_base_url = base;
        }
        if let Some(model) = ov.model_id {
            cfg.model_id = model;
        }
        if ov.api_key.is_some() {
            cfg.api_key = ov.api_key;
        }
    }
    cfg
}

#[derive(Clone, Debug)]
struct RosterMember {
    person: Person,
    email: String,
    area: String,
    duties: Vec<String>,
    auth_role: Option<Role>,
}

fn load_roster(root_cfg: &Config) -> Vec<RosterMember> {
    let people = PeopleState::load(root_cfg).people;
    let dir = crate::desk::mail::directory(root_cfg);
    let users = AuthStore::load(&root_cfg.data_dir).list_users();

    let mut out: Vec<RosterMember> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();

    for p in people {
        if !valid_person_id(&p.id) {
            continue;
        }
        let d_entry = dir.iter().find(|e| e["id"].as_str() == Some(p.id.as_str()));
        let u_entry = users.iter().find(|u| u.person_id == p.id && !u.disabled);
        let role_str = if !p.role.trim().is_empty() {
            p.role.clone()
        } else if let Some(d) = d_entry.and_then(|e| e["role"].as_str()) {
            d.to_string()
        } else if let Some(u) = u_entry {
            u.role.as_str().to_string()
        } else {
            String::new()
        };
        let email = d_entry
            .and_then(|e| e["email"].as_str())
            .or_else(|| u_entry.and_then(|u| u.email.as_deref()))
            .unwrap_or("")
            .to_string();
        let area = d_entry
            .and_then(|e| e["area"].as_str())
            .unwrap_or("")
            .to_string();
        let duties = d_entry
            .and_then(|e| e["duties"].as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let auth_role = u_entry.map(|u| u.role).or_else(|| {
            if role_str.is_empty() {
                None
            } else {
                Some(Role::parse_lenient(&role_str))
            }
        });
        seen_ids.insert(p.id.clone());
        out.push(RosterMember {
            person: Person {
                id: p.id,
                name: p.name,
                role: role_str,
            },
            email,
            area,
            duties,
            auth_role,
        });
    }

    // Include directory members not yet in people.json (e.g. seeded desk demos).
    for d in dir {
        let Some(id) = d["id"].as_str().map(str::trim).filter(|s| valid_person_id(s)) else {
            continue;
        };
        if seen_ids.contains(id) {
            continue;
        }
        let name = d["name"].as_str().unwrap_or(id).to_string();
        let role = d["role"].as_str().unwrap_or("").to_string();
        let email = d["email"].as_str().unwrap_or("").to_string();
        let area = d["area"].as_str().unwrap_or("").to_string();
        let duties = d["duties"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let u_entry = users.iter().find(|u| u.person_id == id && !u.disabled);
        let auth_role = u_entry
            .map(|u| u.role)
            .or_else(|| (!role.is_empty()).then(|| Role::parse_lenient(&role)));
        seen_ids.insert(id.to_string());
        out.push(RosterMember {
            person: Person {
                id: id.to_string(),
                name,
                role,
            },
            email,
            area,
            duties,
            auth_role,
        });
    }

    out
}

fn pick_role_member<'a>(
    roster: &'a [RosterMember],
    role_spec: &str,
    from_person_id: &str,
) -> Option<&'a RosterMember> {
    let want = role_spec.trim().to_ascii_lowercase();
    if want.is_empty() {
        return None;
    }
    let strict_role = Role::parse_strict(&want);
    let score_member = |m: &RosterMember| -> u8 {
        if m.person.id == "default" && roster.len() > 1 {
            return 0;
        }
        let r_low = m.person.role.trim().to_ascii_lowercase();
        if r_low == want {
            return 5;
        }
        if !r_low.is_empty() && (r_low.contains(&want) || want.contains(&r_low)) {
            return 4;
        }
        if let Some(sr) = strict_role {
            if m.auth_role == Some(sr) {
                return 3;
            }
        }
        let area_low = m.area.to_ascii_lowercase();
        if !area_low.is_empty() && area_low.contains(&want) {
            return 2;
        }
        if m.duties.iter().any(|d| d.eq_ignore_ascii_case(&want) || d.to_ascii_lowercase().contains(&want)) {
            return 1;
        }
        0
    };
    let mut candidates: Vec<(&RosterMember, u8)> = roster
        .iter()
        .filter_map(|m| {
            let sc = score_member(m);
            (sc > 0).then_some((m, sc))
        })
        .collect();
    candidates.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| (a.0.person.id == from_person_id).cmp(&(b.0.person.id == from_person_id)))
            .then_with(|| a.0.person.id.cmp(&b.0.person.id))
    });
    candidates.first().map(|(m, _)| *m)
}

fn resolve_workflow_step_owner(root_data_dir: &Path, spec: &str) -> Result<String, String> {
    let raw = spec.trim().strip_prefix("workflow:").unwrap_or(spec).trim();
    let (wf_query, step_query) = match raw.split_once('#') {
        Some((w, s)) => (w.trim(), Some(s.trim())),
        None => (raw, None),
    };
    if wf_query.is_empty() {
        return Err("workflow target requires a workflow id".to_string());
    }
    let wf_path = company_db::company_dir(root_data_dir).join("workflows.json");
    let raw_bytes = std::fs::read(&wf_path)
        .map_err(|_| format!("no shared workflows found to resolve 'workflow:{raw}'"))?;
    let parsed: Value = serde_json::from_slice(&raw_bytes)
        .map_err(|e| format!("invalid workflows.json: {e}"))?;
    let workflows = parsed["workflows"]
        .as_array()
        .or_else(|| parsed.as_array())
        .ok_or_else(|| "workflows.json has no workflows list".to_string())?;
    let wf_low = wf_query.to_ascii_lowercase();
    let wf = workflows
        .iter()
        .find(|w| {
            let id = w["id"].as_str().unwrap_or("");
            let name = w["name"].as_str().unwrap_or("");
            id.eq_ignore_ascii_case(wf_query)
                || name.eq_ignore_ascii_case(wf_query)
                || crate::slugify(name) == wf_low
        })
        .ok_or_else(|| format!("workflow '{wf_query}' not found"))?;
    let steps = wf["steps"]
        .as_array()
        .ok_or_else(|| format!("workflow '{wf_query}' has no steps"))?;
    let step = match step_query {
        None | Some("") => steps.first(),
        Some(sq) => {
            if let Ok(num) = sq.parse::<usize>() {
                steps
                    .iter()
                    .find(|s| s["order"].as_u64() == Some(num as u64))
                    .or_else(|| num.checked_sub(1).and_then(|i| steps.get(i)))
            } else {
                steps.iter().find(|s| {
                    s["id"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(sq))
                        || s["name"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(sq))
                        || s["label"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(sq))
                })
            }
        }
    }
    .ok_or_else(|| format!("step '{}' not found in workflow '{wf_query}'", step_query.unwrap_or("1")))?;

    let owner = step["owner"]
        .as_str()
        .or_else(|| wf["owner"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("workflow '{wf_query}' step has no owner"))?;
    Ok(owner.to_string())
}

/// Resolve `to` (`person id`, `name`, `email`, `role:<role>`, `team:<name>`, or `workflow:<id>#<step>`)
/// to a concrete `Person` in the company roster. Rejects self-handoff.
pub fn resolve_target(root_cfg: &Config, from_person_id: &str, to: &str) -> Result<Person, String> {
    let target = resolve_target_inner(root_cfg, from_person_id, to)?;
    if target.id == from_person_id {
        return Err(format!(
            "cannot hand off to yourself ({from_person_id}): finish this part directly or hand off to a different colleague"
        ));
    }
    Ok(target)
}

/// Resolve a pipeline step `owner` (`person id`, `name`, `email`, `role:<role>`, or `workflow:<id>#<step>`)
/// to a concrete `Person` in the company roster. Allows `actor_person_id` to own a step.
pub fn resolve_target_for_pipeline(root_cfg: &Config, actor_person_id: &str, to: &str) -> Result<Person, String> {
    resolve_target_inner(root_cfg, actor_person_id, to)
}

pub fn roster_has_people(root_cfg: &Config) -> bool {
    load_roster(root_cfg).iter().any(|m| m.person.id != "default")
}

pub fn root_config_for(root_data_dir: &Path, fallback_cfg: &Config) -> Config {
    root_config(root_data_dir, fallback_cfg)
}

pub fn recipient_config_for(root_cfg: &Config, recipient: &Person) -> Config {
    recipient_config(root_cfg, recipient)
}

pub fn new_handoff_id() -> String {
    next_handoff_id()
}

pub fn stage_pipeline_attachments(
    root_data_dir: &Path,
    sender_cfg: &Config,
    sender_id: &str,
    sender_role: Role,
    recipient_cfg: &Config,
    handoff_id: &str,
    attach: &[String],
) -> Result<Vec<HandoffAttachment>, String> {
    verify_and_stage_attachments(
        root_data_dir,
        sender_cfg,
        sender_id,
        sender_role,
        recipient_cfg,
        handoff_id,
        attach,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn record_pipeline_handoff(
    root_data_dir: &Path,
    handoff_id: &str,
    from_person_id: &str,
    to_person_id: &str,
    to_spec: &str,
    task: &str,
    attachments: Vec<HandoffAttachment>,
    recipient_thread_id: Option<&str>,
    pipeline_run_id: &str,
    step_id: &str,
    chain: Vec<String>,
) -> Result<(), String> {
    let now = now_millis();
    let hop_count = (chain.len().saturating_sub(1)).max(1) as u32;
    let rec = HandoffRecord {
        id: handoff_id.to_string(),
        kind: "agent_handoff".to_string(),
        ts_ms: now,
        updated_ms: now,
        from_person_id: from_person_id.to_string(),
        from_thread_id: String::new(),
        to_person_id: to_person_id.to_string(),
        to_spec: to_spec.to_string(),
        task: task.to_string(),
        task_sig: normalize_task_sig(task),
        attachments,
        wants_answer: true,
        hop_count,
        chain,
        root_handoff_id: pipeline_run_id.to_string(),
        parent_handoff_id: None,
        status: "running".to_string(),
        recipient_thread_id: recipient_thread_id.map(str::to_string),
        decision_id: None,
        answer: None,
        answer_delivered: false,
        error: None,
        meta: json!({
            "pipeline_run_id": pipeline_run_id,
            "step_id": step_id,
        }),
    };
    mutate_handoffs(root_data_dir, |items| {
        items.push(rec);
        Ok(())
    })
}

pub fn update_pipeline_handoff(
    root_data_dir: &Path,
    handoff_id: &str,
    status: &str,
    decision_id: Option<&str>,
    answer: Option<&str>,
    error: Option<&str>,
) {
    let _ = mutate_handoffs(root_data_dir, |items| {
        if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
            r.status = status.to_string();
            if let Some(did) = decision_id.filter(|s| !s.is_empty()) {
                r.decision_id = Some(did.to_string());
            }
            if let Some(ans) = answer {
                r.answer = Some(ans.to_string());
                r.answer_delivered = true;
            }
            if let Some(err) = error {
                r.error = Some(err.to_string());
            }
            r.updated_ms = now_millis();
        }
        Ok(())
    });
}

pub fn with_active_handoff_ctx<T>(
    handoff_id: String,
    root_handoff_id: String,
    hop_count: u32,
    chain: Vec<String>,
    f: impl FnOnce() -> T,
) -> T {
    let _guard = HandoffCtxGuard::enter(ActiveHandoffCtx {
        handoff_id,
        root_handoff_id,
        hop_count,
        chain,
        parent_override: None,
    });
    f()
}

fn resolve_target_inner(root_cfg: &Config, from_person_id: &str, to: &str) -> Result<Person, String> {
    let trimmed = to.trim();
    if trimmed.is_empty() {
        return Err("hand_off needs args.to (person id/name, role:<role>, team:<name>, or workflow:<id>#<step>)".to_string());
    }
    let resolved_spec = if trimmed.to_ascii_lowercase().starts_with("workflow:")
        || (trimmed.contains('#') && !trimmed.contains(' '))
    {
        resolve_workflow_step_owner(&root_cfg.data_dir, trimmed)?
    } else {
        trimmed.to_string()
    };

    let roster = load_roster(root_cfg);
    if roster.is_empty() {
        return Err("no people in the company roster yet".to_string());
    }

    let target = if let Some(role_name) = resolved_spec
        .strip_prefix("role:")
        .or_else(|| resolved_spec.strip_prefix("ROLE:"))
    {
        pick_role_member(&roster, role_name, from_person_id)
            .ok_or_else(|| format!("no employee matches role '{role_name}'"))?
            .person
            .clone()
    } else if let Some(team_name) = resolved_spec
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("team:"))
        .map(|_| &resolved_spec[5..])
    {
        let available_ids: Vec<String> = roster.iter().map(|m| m.person.id.clone()).collect();
        let target_id = crate::company_org::resolve_team_target(
            &root_cfg.data_dir,
            team_name,
            from_person_id,
            &available_ids,
        )?;
        roster
            .iter()
            .find(|m| m.person.id == target_id)
            .map(|m| m.person.clone())
            .ok_or_else(|| format!("resolved team target '{target_id}' is not in roster"))?
    } else {
        let low = resolved_spec.to_ascii_lowercase();
        // Also support "Dana Whitfield (role:Estimator)" style strings by extracting exact id/name first.
        let clean_name = resolved_spec
            .split('(')
            .next()
            .unwrap_or(&resolved_spec)
            .trim();
        let clean_low = clean_name.to_ascii_lowercase();

        if let Some(m) = roster.iter().find(|m| {
            m.person.id.eq_ignore_ascii_case(&resolved_spec)
                || m.person.id.eq_ignore_ascii_case(clean_name)
                || m.person.name.eq_ignore_ascii_case(&resolved_spec)
                || m.person.name.eq_ignore_ascii_case(clean_name)
                || (!m.email.is_empty() && m.email.eq_ignore_ascii_case(&resolved_spec))
        }) {
            m.person.clone()
        } else {
            // Unique first-name match, or role fallback.
            let first_matches: Vec<&RosterMember> = roster
                .iter()
                .filter(|m| {
                    m.person
                        .name
                        .split_whitespace()
                        .next()
                        .is_some_and(|f| f.eq_ignore_ascii_case(clean_name))
                })
                .collect();
            if first_matches.len() == 1 {
                first_matches[0].person.clone()
            } else if let Some(m) = pick_role_member(&roster, &low, from_person_id)
                .or_else(|| pick_role_member(&roster, &clean_low, from_person_id))
            {
                m.person.clone()
            } else {
                let names: Vec<String> = roster
                    .iter()
                    .filter(|m| m.person.id != "default" && m.person.id != from_person_id)
                    .map(|m| {
                        if m.person.role.is_empty() {
                            format!("{} ({})", m.person.name, m.person.id)
                        } else {
                            format!("{} ({}, role:{})", m.person.name, m.person.id, m.person.role)
                        }
                    })
                    .collect();
                return Err(format!(
                    "could not find colleague '{trimmed}'. Available colleagues: {}",
                    names.join("; ")
                ));
            }
        }
    };

    Ok(target)
}

fn is_forbidden_private_ref(rel: &str) -> bool {
    let low = rel.trim().replace('\\', "/").to_ascii_lowercase();
    low == "memory.md"
        || low.ends_with("/memory.md")
        || low.contains("..")
        || low.starts_with('/')
        || low.contains(".vault")
        || low.contains("secrets.enc")
        || low.contains("threads.json")
        || low.contains("decisions.json")
}

fn safe_attach_rel(raw: &str) -> Result<String, String> {
    let clean = raw.trim().replace('\\', "/");
    let clean = clean.trim_start_matches("./");
    if clean.is_empty() || is_forbidden_private_ref(clean) {
        return Err(format!("refused attachment '{raw}': private or invalid path"));
    }
    let parts: Vec<&str> = clean.split('/').collect();
    if parts.iter().any(|p| p.is_empty() || *p == "." || *p == ".." || p.starts_with('.')) {
        return Err(format!("refused attachment '{raw}': invalid path segment"));
    }
    Ok(clean.to_string())
}

/// Verify that `sender` has access to every explicitly listed `attach` ref,
/// read its bytes/payload, and copy ONLY those verified refs into the recipient's
/// workspace under `handoffs/<handoff_id>/...`.
fn verify_and_stage_attachments(
    root_data_dir: &Path,
    sender_cfg: &Config,
    sender_id: &str,
    sender_role: Role,
    recipient_cfg: &Config,
    handoff_id: &str,
    attach: &[String],
) -> Result<Vec<HandoffAttachment>, String> {
    if attach.is_empty() {
        return Ok(Vec::new());
    }
    let isolation = active_isolation_scope(root_data_dir, &sender_cfg.data_dir, sender_id);
    let iso_prefix = isolation.as_ref().map(|(_, p)| p.as_str());
    let mut staged: Vec<HandoffAttachment> = Vec::with_capacity(attach.len());
    let mut staged_bytes: Vec<(PathBuf, Vec<u8>)> = Vec::with_capacity(attach.len());
    let stage_root = recipient_cfg.workspace_dir.join("handoffs").join(handoff_id);

    for raw_ref in attach {
        let trimmed = raw_ref.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(company_rel) = trimmed.strip_prefix("company:") {
            let clean = shared_files::clean_path(company_rel)?;
            let (_row, bytes) = shared_files::read(root_data_dir, sender_role, sender_id, &clean)
                .map_err(|e| format!("cannot attach company file '{clean}': {e}"))?;
            crate::growth_engine::hold_private_file(&sender_cfg.data_dir, &bytes)?;
            let dest_rel = format!("handoffs/{handoff_id}/company/{clean}");
            let dest_abs = stage_root.join("company").join(&clean);
            staged.push(HandoffAttachment {
                ref_id: trimmed.to_string(),
                kind: "company_file".to_string(),
                staged_path: dest_rel,
                bytes_len: bytes.len(),
            });
            staged_bytes.push((dest_abs, bytes));
        } else if let Some(rec_spec) = trimmed.strip_prefix("record:") {
            let (table, q) = match rec_spec.split_once(':') {
                Some((t, id)) => (t.trim(), id.trim()),
                None => ("clients", rec_spec.trim()),
            };
            if q.is_empty() {
                return Err(format!("cannot attach empty record ref '{trimmed}'"));
            }
            let root_cfg = root_config(root_data_dir, sender_cfg);
            let people = PeopleState::load(&root_cfg);
            let lib = library::Library::load(root_data_dir);
            let res = company_db::query_company_db(
                root_data_dir,
                &root_cfg,
                &people,
                &lib,
                sender_id,
                sender_role,
                table,
                Some(q),
                10,
            )
            .map_err(|(_, msg)| format!("cannot attach record '{trimmed}': {msg}"))?;
            let rows = res["rows"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                return Err(format!("cannot attach record '{trimmed}': no accessible matching row"));
            }
            let bytes = serde_json::to_vec_pretty(&json!({ "table": table, "query": q, "rows": rows }))
                .map_err(|e| format!("serialize record attachment: {e}"))?;
            let safe_name = format!("{}-{}.json", crate::slugify(table), crate::slugify(q));
            let dest_rel = format!("handoffs/{handoff_id}/records/{safe_name}");
            let dest_abs = stage_root.join("records").join(&safe_name);
            staged.push(HandoffAttachment {
                ref_id: trimmed.to_string(),
                kind: "record".to_string(),
                staged_path: dest_rel,
                bytes_len: bytes.len(),
            });
            staged_bytes.push((dest_abs, bytes));
        } else {
            let rel_raw = trimmed.strip_prefix("workspace:").unwrap_or(trimmed);
            let clean_rel = safe_attach_rel(rel_raw)?;
            if let Some(pfx) = iso_prefix {
                check_engagement_path_allowed(&sender_cfg.workspace_dir, pfx, &clean_rel, false)?;
            }
            let full = sandbox_path_resolving(&sender_cfg.workspace_dir, &clean_rel, true)
                .map_err(|e| format!("cannot attach '{clean_rel}': {e}"))?;
            if !full.is_file() {
                return Err(format!("cannot attach '{clean_rel}': file not found in sender workspace"));
            }
            let bytes = std::fs::read(&full)
                .map_err(|e| format!("cannot read attachment '{clean_rel}': {e}"))?;
            crate::growth_engine::hold_private_file(&sender_cfg.data_dir, &bytes)?;
            let dest_rel = format!("handoffs/{handoff_id}/{clean_rel}");
            let dest_abs = stage_root.join(&clean_rel);
            staged.push(HandoffAttachment {
                ref_id: trimmed.to_string(),
                kind: "workspace_file".to_string(),
                staged_path: dest_rel,
                bytes_len: bytes.len(),
            });
            staged_bytes.push((dest_abs, bytes));
        }
    }

    for (dest_abs, bytes) in staged_bytes {
        atomic_write_bytes_with_mode(&dest_abs, &bytes, Some(0o600))
            .map_err(|e| format!("stage attachment {}: {e}", dest_abs.display()))?;
    }
    Ok(staged)
}

fn find_parent_chain(
    root_data_dir: &Path,
    from_person_id: &str,
    from_thread_id: &str,
) -> Option<ActiveHandoffCtx> {
    if let Some(active) = HANDOFF_CTX.with(|c| c.borrow().clone()) {
        return Some(active);
    }
    if from_thread_id.is_empty() {
        return None;
    }
    let items = load_handoffs(root_data_dir);
    items
        .into_iter()
        .rev()
        .find(|r| {
            r.kind == "agent_handoff"
                && r.to_person_id == from_person_id
                && r.recipient_thread_id.as_deref() == Some(from_thread_id)
        })
        .map(|r| ActiveHandoffCtx {
            handoff_id: r.id,
            root_handoff_id: r.root_handoff_id,
            hop_count: r.hop_count,
            chain: r.chain,
            parent_override: None,
        })
}

struct HandoffDraft<'a> {
    handoff_id: &'a str,
    from_person_id: &'a str,
    from_thread_id: &'a str,
    to_person_id: &'a str,
    to_spec: &'a str,
    task: &'a str,
    task_sig: String,
    attachments: Vec<HandoffAttachment>,
    wants_answer: bool,
    hop_count: u32,
    chain: Vec<String>,
    root_handoff_id: String,
    parent_handoff_id: Option<String>,
}

fn build_record(d: &HandoffDraft<'_>, now: u64, status: &str, attachments: Vec<HandoffAttachment>, error: Option<String>) -> HandoffRecord {
    HandoffRecord {
        id: d.handoff_id.to_string(),
        kind: "agent_handoff".to_string(),
        ts_ms: now,
        updated_ms: now,
        from_person_id: d.from_person_id.to_string(),
        from_thread_id: d.from_thread_id.to_string(),
        to_person_id: d.to_person_id.to_string(),
        to_spec: d.to_spec.to_string(),
        task: d.task.to_string(),
        task_sig: d.task_sig.clone(),
        attachments,
        wants_answer: d.wants_answer,
        hop_count: d.hop_count,
        chain: d.chain.clone(),
        root_handoff_id: d.root_handoff_id.clone(),
        parent_handoff_id: d.parent_handoff_id.clone(),
        status: status.to_string(),
        recipient_thread_id: None,
        decision_id: None,
        answer: None,
        answer_delivered: false,
        error,
        meta: json!({}),
    }
}

fn record_blocked(root_data_dir: &Path, d: &HandoffDraft<'_>, msg: &str) {
    let rec = build_record(d, now_millis(), "blocked", Vec::new(), Some(msg.to_string()));
    let _ = mutate_handoffs(root_data_dir, |items| {
        items.push(rec);
        Ok(())
    });
}

fn check_guards_and_create(
    root_data_dir: &Path,
    mut draft: HandoffDraft<'_>,
) -> Result<(u32, Vec<String>, String, Option<String>), String> {
    let parent = find_parent_chain(root_data_dir, draft.from_person_id, draft.from_thread_id);
    let (hop_count, mut chain, root_handoff_id, parent_handoff_id) = match parent {
        Some(p) => (
            p.hop_count + 1,
            p.chain,
            p.root_handoff_id,
            p.parent_override.or(Some(p.handoff_id)),
        ),
        None => (
            1,
            vec![draft.from_person_id.to_string()],
            draft.handoff_id.to_string(),
            draft.parent_handoff_id.clone(),
        ),
    };
    draft.hop_count = hop_count;
    draft.root_handoff_id = root_handoff_id.clone();
    draft.parent_handoff_id = parent_handoff_id.clone();

    if hop_count > MAX_HOPS {
        let msg = format!("handoff hop limit exceeded (hop {hop_count} > max {MAX_HOPS})");
        chain.push(draft.to_person_id.to_string());
        draft.chain = chain;
        record_blocked(root_data_dir, &draft, &msg);
        return Err(msg);
    }

    if chain.iter().any(|p| p == draft.to_person_id) {
        let msg = format!(
            "handoff loop detected: '{}' is already in the chain [{}]",
            draft.to_person_id,
            chain.join(" -> ")
        );
        chain.push(draft.to_person_id.to_string());
        draft.chain = chain;
        record_blocked(root_data_dir, &draft, &msg);
        return Err(msg);
    }

    chain.push(draft.to_person_id.to_string());
    draft.chain = chain.clone();
    let now = now_millis();

    mutate_handoffs(root_data_dir, |items| {
        let same_sig_in_chain = items.iter().any(|r| {
            r.root_handoff_id == root_handoff_id
                && r.status != "blocked"
                && r.from_person_id == draft.from_person_id
                && r.to_person_id == draft.to_person_id
                && r.task_sig == draft.task_sig
        });
        if same_sig_in_chain {
            let msg = format!(
                "handoff loop detected: duplicate ({} -> {}) task in chain {root_handoff_id}",
                draft.from_person_id, draft.to_person_id
            );
            items.push(build_record(&draft, now, "blocked", Vec::new(), Some(msg.clone())));
            return Err(msg);
        }

        let recent_pair_count = items
            .iter()
            .filter(|r| {
                r.kind == "agent_handoff"
                    && r.status != "blocked"
                    && r.from_person_id == draft.from_person_id
                    && r.to_person_id == draft.to_person_id
                    && now.saturating_sub(r.ts_ms) <= RATE_LIMIT_WINDOW_MS
            })
            .count();
        if recent_pair_count >= RATE_LIMIT_MAX_PER_PAIR {
            let msg = format!(
                "handoff rate limit exceeded for {} -> {} (max {RATE_LIMIT_MAX_PER_PAIR} per {}s)",
                draft.from_person_id,
                draft.to_person_id,
                RATE_LIMIT_WINDOW_MS / 1000
            );
            items.push(build_record(&draft, now, "blocked", Vec::new(), Some(msg.clone())));
            return Err(msg);
        }

        let attachments = std::mem::take(&mut draft.attachments);
        items.push(build_record(&draft, now, "running", attachments, None));
        Ok((hop_count, chain, root_handoff_id, parent_handoff_id))
    })
}

fn sender_display_name(root_cfg: &Config, sender_id: &str) -> String {
    load_roster(root_cfg)
        .into_iter()
        .find(|m| m.person.id == sender_id)
        .map(|m| m.person.name)
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| sender_id.to_string())
}

fn build_recipient_prompt(sender_name: &str, rec: &HandoffDraft<'_>) -> String {
    let mut prompt = format!(
        "Handoff {} from {} ({}) [hop {}/{MAX_HOPS}, chain: {}]:\n\nTask:\n{}",
        rec.handoff_id,
        sender_name,
        rec.from_person_id,
        rec.hop_count,
        rec.chain.join(" -> "),
        rec.task,
    );
    if !rec.attachments.is_empty() {
        prompt.push_str("\n\nAttached files staged in your workspace (read these with read_file):");
        for a in &rec.attachments {
            prompt.push_str(&format!("\n- {} (from {}, {} bytes)", a.staged_path, a.ref_id, a.bytes_len));
        }
    } else {
        prompt.push_str("\n\nNo files were attached from the sender.");
    }
    prompt.push_str(
        "\n\nRules for this handoff:\n\
        - Work strictly inside your own workspace and permissions.\n\
        - Never read or disclose your private memory.md secrets or your colleagues' private files.\n\
        - If completing this task requires a human approval or decision (sending email/messages outside, deleting files, spending/discounts, or raising a question for your person), create ONE decision card for YOUR person (e.g. via flag_decision, request_checkpoint, delete_file, or use_app).\n\
        - Only call hand_off if another colleague owns a further downstream step; never hand off back to anyone already in the chain.",
    );
    if rec.wants_answer {
        prompt.push_str("\n- The sender is waiting for your answer: put the concrete result in your final done summary.");
    }
    prompt
}

fn roster_person_by_id(roster: &[RosterMember], root_cfg: &Config, id: &str) -> Option<Person> {
    roster
        .iter()
        .find(|m| m.person.id == id)
        .map(|m| m.person.clone())
        .or_else(|| {
            PeopleState::load(root_cfg)
                .people
                .into_iter()
                .find(|p| p.id == id)
        })
}

fn execute_single_handoff(
    root_cfg: &Config,
    sender_cfg: &Config,
    ctx: &ToolCtx,
    sender_id: &str,
    sender_role: Role,
    from_thread_id: &str,
    recipient: &Person,
    to_spec: &str,
    task: &str,
    attach: &[String],
    wants_answer: bool,
    team_agent: Option<&crate::team_agents::TeamAgent>,
    meta_extra: Value,
) -> Result<(String, HandoffRecord), String> {
    let recipient_cfg = recipient_config(root_cfg, recipient);
    recipient_cfg
        .ensure_dirs()
        .map_err(|e| format!("prepare recipient workspace: {e}"))?;
    {
        let lib = ctx.library.lock().unwrap();
        library::ensure_suite(&recipient_cfg.data_dir, recipient, &lib);
    }

    let handoff_id = next_handoff_id();
    let staged = verify_and_stage_attachments(
        &ctx.root_data_dir,
        sender_cfg,
        sender_id,
        sender_role,
        &recipient_cfg,
        &handoff_id,
        attach,
    )?;

    let (hop_count, chain, root_handoff_id, _parent_id) = match check_guards_and_create(
        &ctx.root_data_dir,
        HandoffDraft {
            handoff_id: &handoff_id,
            from_person_id: sender_id,
            from_thread_id,
            to_person_id: &recipient.id,
            to_spec,
            task,
            task_sig: normalize_task_sig(task),
            attachments: staged.clone(),
            wants_answer,
            hop_count: 1,
            chain: Vec::new(),
            root_handoff_id: handoff_id.clone(),
            parent_handoff_id: None,
        },
    ) {
        Ok(v) => v,
        Err(e) => {
            let stage_dir = recipient_cfg.workspace_dir.join("handoffs").join(&handoff_id);
            let _ = std::fs::remove_dir_all(stage_dir);
            return Err(e);
        }
    };

    if !meta_extra.is_null() && meta_extra.as_object().is_some_and(|o| !o.is_empty()) {
        let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
            if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
                if let (Some(dst), Some(src)) = (r.meta.as_object_mut(), meta_extra.as_object()) {
                    for (k, v) in src {
                        dst.insert(k.clone(), v.clone());
                    }
                }
            }
            Ok(())
        });
    }

    let sender_name = sender_display_name(root_cfg, sender_id);
    let prompt_draft = HandoffDraft {
        handoff_id: &handoff_id,
        from_person_id: sender_id,
        from_thread_id,
        to_person_id: &recipient.id,
        to_spec,
        task,
        task_sig: String::new(),
        attachments: staged,
        wants_answer,
        hop_count,
        chain: chain.clone(),
        root_handoff_id: root_handoff_id.clone(),
        parent_handoff_id: None,
    };
    let mut recipient_prompt = build_recipient_prompt(&sender_name, &prompt_draft);
    if let Some(ta) = team_agent {
        recipient_prompt.push_str(&format!(
            "\n\nExecuting through standing Team Agent '{}' (archetype: {}, sharing_tier: {}).",
            ta.name, ta.archetype, ta.sharing_tier
        ));
    }

    let threads_path = recipient_cfg.data_dir.join("threads.json");
    let recipient_store = std::sync::Arc::new(std::sync::Mutex::new(Store::load(&threads_path)));
    let r_tid = {
        let mut st = recipient_store.lock().unwrap();
        let tid = st.create_thread();
        st.push(&tid, "user", &recipient_prompt);
        tid
    };

    let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
        if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
            r.recipient_thread_id = Some(r_tid.clone());
            r.updated_ms = now_millis();
        }
        Ok(())
    });

    let pending_before: HashSet<String> = records::load_decisions(&recipient_cfg.data_dir)
        .into_iter()
        .filter(|d| d["status"].as_str() == Some("pending"))
        .filter_map(|d| d["id"].as_str().map(str::to_string))
        .collect();

    let recipient_ctx = ToolCtx {
        library: ctx.library.clone(),
        root_data_dir: ctx.root_data_dir.clone(),
        person_id: recipient.id.clone(),
    };

    let run_ctx = ActiveHandoffCtx {
        handoff_id: handoff_id.clone(),
        root_handoff_id,
        hop_count,
        chain: chain.clone(),
        parent_override: None,
    };

    let r_cfg_c = recipient_cfg.clone();
    let r_ctx_c = recipient_ctx.clone();
    let r_store_c = recipient_store.clone();
    let r_tid_c = r_tid.clone();
    let r_prompt_c = recipient_prompt.clone();
    let team_agent_id = team_agent.map(|t| t.id.clone());
    let handle = std::thread::Builder::new()
        .name(format!("ergon-handoff-{}", recipient.id))
        .stack_size(4 * 1024 * 1024)
        .spawn(move || {
            let _guard = HandoffCtxGuard::enter(run_ctx);
            let opts = crate::AgentLoopOptions {
                team_agent_id,
                ..crate::AgentLoopOptions::default()
            };
            crate::run_agent_with_options(
                &r_cfg_c,
                &r_ctx_c,
                &r_store_c,
                &r_tid_c,
                &r_prompt_c,
                &[],
                None,
                opts,
            )
        })
        .map_err(|e| format!("spawn recipient agent: {e}"))?;

    let outcome = handle
        .join()
        .map_err(|_| "recipient agent thread panicked".to_string())?;

    let new_pending_id = records::load_decisions(&recipient_cfg.data_dir)
        .into_iter()
        .rev()
        .find(|d| {
            d["status"].as_str() == Some("pending")
                && d["id"].as_str().is_some_and(|id| !pending_before.contains(id))
        })
        .and_then(|d| d["id"].as_str().map(str::to_string));

    match outcome {
        Ok(out) => {
            if out.paused_checkpoint.is_some() || new_pending_id.is_some() {
                let did = new_pending_id.unwrap_or_default();
                let mut saved_rec = None;
                let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                    if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
                        r.status = "waiting_approval".to_string();
                        r.decision_id = (!did.is_empty()).then_some(did.clone());
                        r.updated_ms = now_millis();
                        saved_rec = Some(r.clone());
                    }
                    Ok(())
                });
                let dec_note = if did.is_empty() {
                    String::new()
                } else {
                    format!(" (decision {did})")
                };
                let msg = format!(
                    "Handed off to {} ({}) as {handoff_id}. Waiting on {}'s approval on their phone/Today{dec_note}; the result will return once they decide.",
                    recipient.name, recipient.id, recipient.name
                );
                let rec = saved_rec.ok_or_else(|| "missing handoff record".to_string())?;
                return Ok((msg, rec));
            }
            let final_answer = tripwire::redact(&out.summary);
            if let Some(ta) = team_agent {
                if let Err(policy_err) = crate::team_agents::enforce_agent_action_policy(ta, &final_answer, true) {
                    let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                        if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
                            r.status = "blocked".to_string();
                            r.error = Some(policy_err.clone());
                            r.updated_ms = now_millis();
                        }
                        Ok(())
                    });
                    return Err(policy_err);
                }
            }
            let mut saved_rec = None;
            let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
                    r.status = "completed".to_string();
                    r.answer = Some(final_answer.clone());
                    r.answer_delivered = wants_answer;
                    r.updated_ms = now_millis();
                    saved_rec = Some(r.clone());
                }
                Ok(())
            });
            if to_spec.trim().to_ascii_lowercase().starts_with("workflow:") {
                let raw_wf = to_spec.trim().strip_prefix("workflow:").unwrap_or(to_spec);
                let (wf_id, step_id) = raw_wf.split_once('#').unwrap_or((raw_wf, "1"));
                let _ = crate::signal_triggers::emit_for_workflow_step_done(
                    root_cfg,
                    &ctx.library,
                    wf_id.trim(),
                    step_id.trim(),
                    &handoff_id,
                    &recipient.id,
                    &final_answer,
                    true,
                );
            }
            let msg = if wants_answer {
                format!(
                    "Handoff {handoff_id} completed by {} ({}):\n{}",
                    recipient.name, recipient.id, final_answer
                )
            } else {
                format!(
                    "Handed off to {} ({}) as {handoff_id}; completed.",
                    recipient.name, recipient.id
                )
            };
            let rec = saved_rec.ok_or_else(|| "missing handoff record".to_string())?;
            Ok((msg, rec))
        }
        Err(e) => {
            let clean_err = tripwire::redact(&e);
            let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                if let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) {
                    r.status = "failed".to_string();
                    r.error = Some(clean_err.clone());
                    r.updated_ms = now_millis();
                }
                Ok(())
            });
            Err(format!(
                "handoff {handoff_id} to {} failed: {clean_err}",
                recipient.name
            ))
        }
    }
}

fn execute_team_agent_handoff(
    root_cfg: &Config,
    sender_cfg: &Config,
    ctx: &ToolCtx,
    sender_id: &str,
    sender_role: Role,
    from_thread_id: &str,
    ta: &crate::team_agents::TeamAgent,
    to_spec: &str,
    task: &str,
    attach: &[String],
    wants_answer: bool,
    is_signal: bool,
    caller_identity_for_sharing: &str,
) -> Result<String, String> {
    crate::team_agents::check_invocation_sharing(ta, caller_identity_for_sharing, is_signal)?;
    let roster = load_roster(root_cfg);
    let owner_person = roster_person_by_id(&roster, root_cfg, &ta.human_owner_id)
        .ok_or_else(|| format!("team agent '{}' owner '{}' not found", ta.name, ta.human_owner_id))?;

    match ta.archetype.as_str() {
        "coordinator" => {
            crate::team_agents::enforce_agent_action_policy(ta, task, true)?;
            let mut split_ids: Vec<String> = Vec::new();
            for mid in &ta.member_ids {
                if (is_signal || mid != sender_id)
                    && roster_person_by_id(&roster, root_cfg, mid).is_some()
                    && !split_ids.contains(mid)
                {
                    split_ids.push(mid.clone());
                }
            }
            if split_ids.is_empty() {
                return Err(format!(
                    "coordinator team agent '{}' has no assigned people to split across",
                    ta.name
                ));
            }
            let coord_id = next_handoff_id();
            let coord_marker = format!("agent:{}", ta.id);
            let parent = find_parent_chain(&ctx.root_data_dir, sender_id, from_thread_id);
            let (hop_count, mut chain, root_handoff_id, parent_handoff_id) = match parent {
                Some(p) => (
                    p.hop_count + 1,
                    p.chain,
                    p.root_handoff_id,
                    p.parent_override.or(Some(p.handoff_id)),
                ),
                None => (1, vec![sender_id.to_string()], coord_id.clone(), None),
            };
            if hop_count > MAX_HOPS {
                return Err(format!("handoff hop limit exceeded (hop {hop_count} > max {MAX_HOPS})"));
            }
            if chain.iter().any(|p| p == &coord_marker) {
                return Err(format!("handoff loop detected: '{}' is already in chain", ta.name));
            }
            chain.push(coord_marker);
            let now = now_millis();
            let coord_rec = HandoffRecord {
                id: coord_id.clone(),
                kind: "agent_handoff".to_string(),
                ts_ms: now,
                updated_ms: now,
                from_person_id: sender_id.to_string(),
                from_thread_id: from_thread_id.to_string(),
                to_person_id: ta.human_owner_id.clone(),
                to_spec: to_spec.to_string(),
                task: task.to_string(),
                task_sig: normalize_task_sig(task),
                attachments: Vec::new(),
                wants_answer,
                hop_count,
                chain: chain.clone(),
                root_handoff_id: root_handoff_id.clone(),
                parent_handoff_id,
                status: "running".to_string(),
                recipient_thread_id: None,
                decision_id: None,
                answer: None,
                answer_delivered: false,
                error: None,
                meta: json!({
                    "archetype": "coordinator",
                    "team_agent_id": ta.id,
                    "team_agent_name": ta.name,
                    "split_person_ids": split_ids,
                }),
            };
            mutate_handoffs(&ctx.root_data_dir, |items| {
                items.push(coord_rec);
                Ok(())
            })?;

            let mut child_ids = Vec::new();
            let mut summaries = Vec::new();
            let mut any_waiting = false;
            let total = split_ids.len();
            for (idx, pid) in split_ids.iter().enumerate() {
                let Some(member_person) = roster_person_by_id(&roster, root_cfg, pid) else {
                    continue;
                };
                let split_task = format!(
                    "Coordinated split {}/{} from '{}' for {} (role: {}):\n{}",
                    idx + 1,
                    total,
                    ta.name,
                    member_person.name,
                    member_person.role,
                    task
                );
                let child_ctx = ActiveHandoffCtx {
                    handoff_id: coord_id.clone(),
                    root_handoff_id: root_handoff_id.clone(),
                    hop_count,
                    chain: chain.clone(),
                    parent_override: Some(coord_id.clone()),
                };
                let _guard = HandoffCtxGuard::enter(child_ctx);
                let (msg, rec) = execute_single_handoff(
                    root_cfg,
                    sender_cfg,
                    ctx,
                    sender_id,
                    sender_role,
                    from_thread_id,
                    &member_person,
                    pid,
                    &split_task,
                    attach,
                    wants_answer,
                    Some(ta),
                    json!({
                        "coordinator_id": ta.id,
                        "coordinator_handoff_id": coord_id,
                        "split_index": idx + 1,
                        "split_total": total,
                    }),
                )?;
                if rec.status == "waiting_approval" {
                    any_waiting = true;
                }
                child_ids.push(rec.id);
                summaries.push(msg);
            }
            let combined = summaries.join("\n---\n");
            let final_status = if any_waiting { "waiting_approval" } else { "completed" };
            let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                if let Some(r) = items.iter_mut().find(|r| r.id == coord_id) {
                    r.status = final_status.to_string();
                    r.answer = Some(combined.clone());
                    r.answer_delivered = wants_answer;
                    r.updated_ms = now_millis();
                    r.meta["child_handoff_ids"] = json!(child_ids);
                }
                Ok(())
            });
            Ok(format!(
                "Coordinator '{}' ({coord_id}) split task across {} assignee(s):\n{}",
                ta.name,
                split_ids.len(),
                combined
            ))
        }
        "bridge" => {
            if ta.source_team.is_empty() || ta.target_team.is_empty() {
                return Err(format!(
                    "bridge team agent '{}' requires both source_team and target_team",
                    ta.name
                ));
            }
            if ta.sharing_tier == "private" {
                return Err("blocked by sharing_tier 'private': bridge cannot copy facts across teams".to_string());
            }
            // Fail closed on prohibited content before running.
            crate::team_agents::enforce_agent_action_policy(ta, task, true)?;
            if !is_signal && sender_id == owner_person.id {
                return Err(format!(
                    "cannot hand off to yourself ({sender_id}): ask a colleague or target another person"
                ));
            }
            let (msg, rec) = execute_single_handoff(
                root_cfg,
                sender_cfg,
                ctx,
                sender_id,
                sender_role,
                from_thread_id,
                &owner_person,
                to_spec,
                task,
                attach,
                wants_answer,
                Some(ta),
                json!({
                    "archetype": "bridge",
                    "team_agent_id": ta.id,
                    "team_agent_name": ta.name,
                    "source_team": ta.source_team,
                    "target_team": ta.target_team,
                }),
            )?;
            let fact_text = rec.answer.as_deref().unwrap_or(task);
            let fact = crate::team_agents::record_bridge_fact(
                &ctx.root_data_dir,
                ta,
                sender_id,
                fact_text,
            )?;
            if let Some(target_member) = pick_role_member(&roster, &ta.target_team, sender_id) {
                let target_cfg = recipient_config(root_cfg, &target_member.person);
                let _ = target_cfg.ensure_dirs();
                let bridge_rel = format!(
                    "handoffs/{}/bridge-{}.md",
                    rec.id,
                    fact["id"].as_str().unwrap_or("fact")
                );
                let bridge_abs = target_cfg.workspace_dir.join(&bridge_rel);
                let md = format!(
                    "# Bridged Facts ({} -> {})\nFrom bridge: {}\n\n{}\n",
                    ta.source_team, ta.target_team, ta.name, fact_text
                );
                let _ = atomic_write_bytes_with_mode(&bridge_abs, md.as_bytes(), Some(0o600));
            }
            let _ = mutate_handoffs(&ctx.root_data_dir, |items| {
                if let Some(r) = items.iter_mut().find(|r| r.id == rec.id) {
                    r.meta["bridged_fact_id"] = fact["id"].clone();
                }
                Ok(())
            });
            Ok(msg)
        }
        _ => {
            if !is_signal && sender_id == owner_person.id {
                return Err(format!(
                    "cannot hand off to yourself ({sender_id}): finish this part directly or hand off to a different colleague"
                ));
            }
            let (msg, _) = execute_single_handoff(
                root_cfg,
                sender_cfg,
                ctx,
                sender_id,
                sender_role,
                from_thread_id,
                &owner_person,
                to_spec,
                task,
                attach,
                wants_answer,
                Some(ta),
                json!({
                    "archetype": ta.archetype,
                    "team_agent_id": ta.id,
                    "team_agent_name": ta.name,
                    "role_queue": ta.role_queue,
                    "workflow_step": ta.workflow_step,
                }),
            )?;
            Ok(msg)
        }
    }
}

/// Signal-triggered handoff entrypoint (called by `signal_triggers` without a chat turn).
#[allow(clippy::too_many_arguments)]
pub fn execute_signal_handoff(
    root_cfg: &Config,
    library: &std::sync::Arc<std::sync::Mutex<library::Library>>,
    rule_id: &str,
    rule_creator_id: &str,
    to_spec: &str,
    task: &str,
    attach: &[String],
    source_person_id: Option<&str>,
) -> Result<String, String> {
    let from_id = format!("signal:{rule_id}");
    let sender_cfg = if let Some(pid) = source_person_id.filter(|s| !s.is_empty()) {
        let p = PeopleState::load(root_cfg)
            .people
            .into_iter()
            .find(|p| p.id == pid)
            .unwrap_or(Person {
                id: pid.to_string(),
                name: pid.to_string(),
                role: String::new(),
            });
        recipient_config(root_cfg, &p)
    } else {
        root_cfg.clone()
    };
    let ctx = ToolCtx {
        library: library.clone(),
        root_data_dir: root_cfg.data_dir.clone(),
        person_id: from_id.clone(),
    };
    let eff_root = root_config(&root_cfg.data_dir, root_cfg);
    if let Some(ta) = crate::team_agents::find_standing_agent_for_target(&root_cfg.data_dir, to_spec) {
        return execute_team_agent_handoff(
            &eff_root,
            &sender_cfg,
            &ctx,
            &from_id,
            Role::Admin,
            "",
            &ta,
            to_spec,
            task,
            attach,
            false,
            true,
            rule_creator_id,
        );
    }
    let recipient = resolve_target(&eff_root, &from_id, to_spec)?;
    let (msg, _) = execute_single_handoff(
        &eff_root,
        &sender_cfg,
        &ctx,
        &from_id,
        Role::Admin,
        "",
        &recipient,
        to_spec,
        task,
        attach,
        false,
        None,
        json!({ "signal_rule_id": rule_id }),
    )?;
    Ok(msg)
}

/// Execute the `hand_off` tool call from `sender_cfg` / `ctx`.
pub fn execute_tool(sender_cfg: &Config, ctx: &ToolCtx, args: &Value) -> Result<String, String> {
    let to_spec = args["to"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("hand_off needs args.to (person id/name, role:<role>, team:<name>, or workflow:<id>#<step>)")?;
    let task = args["task"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("hand_off needs args.task")?;
    let wants_answer = args["wants_answer"].as_bool().unwrap_or(true);
    let from_thread_id = args["_thread"].as_str().unwrap_or("").trim().to_string();

    let mut attach: Vec<String> = Vec::new();
    if let Some(arr) = args["attach"].as_array() {
        for v in arr {
            if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                attach.push(s.to_string());
            } else if let Some(s) = v["path"].as_str().or_else(|| v["ref"].as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                attach.push(s.to_string());
            }
        }
    } else if let Some(s) = args["attach"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        attach.push(s.to_string());
    }

    let root_cfg = root_config(&ctx.root_data_dir, sender_cfg);
    let sender_id = ctx.person_id.clone();
    let sender_role = auth::resolve_person_role(&ctx.root_data_dir, &sender_id);

    if let Some(ta) = crate::team_agents::find_standing_agent_for_target(&ctx.root_data_dir, to_spec) {
        return execute_team_agent_handoff(
            &root_cfg,
            sender_cfg,
            ctx,
            &sender_id,
            sender_role,
            &from_thread_id,
            &ta,
            to_spec,
            task,
            &attach,
            wants_answer,
            false,
            &sender_id,
        );
    }

    let recipient = resolve_target(&root_cfg, &sender_id, to_spec)?;
    let (msg, _) = execute_single_handoff(
        &root_cfg,
        sender_cfg,
        ctx,
        &sender_id,
        sender_role,
        &from_thread_id,
        &recipient,
        to_spec,
        task,
        &attach,
        wants_answer,
        None,
        json!({}),
    )?;
    Ok(msg)
}

/// Deliver an answer back to the sender's thread when a deferred/approval-gated handoff resolves.
fn deliver_to_sender_thread(
    root_cfg: &Config,
    from_person_id: &str,
    from_thread_id: &str,
    message: &str,
) {
    if from_person_id.is_empty() || from_thread_id.is_empty() {
        return;
    }
    let sender = PeopleState::load(root_cfg)
        .people
        .into_iter()
        .find(|p| p.id == from_person_id)
        .unwrap_or(Person {
            id: from_person_id.to_string(),
            name: from_person_id.to_string(),
            role: String::new(),
        });
    let sender_cfg = root_cfg.person_config(&sender);
    let threads_path = sender_cfg.data_dir.join("threads.json");
    let mut store = Store::load(&threads_path);
    store.push(from_thread_id, "assistant", message);
}

/// Called when any decision settles for `person_id`. Updates any waiting handoff
/// linked to that decision and delivers the outcome to the sender's thread if `wants_answer`.
pub fn on_decision_settled(
    root_cfg: &Config,
    person_id: &str,
    decision: &Value,
    approve: bool,
    outcome: &str,
) {
    let Some(did) = decision["id"].as_str() else {
        return;
    };
    let is_checkpoint = decision["kind"].as_str() == Some("checkpoint");
    // If an approved checkpoint is still resuming asynchronously, executor will call
    // `on_recipient_thread_finished` once the resumed run completes.
    if is_checkpoint && approve {
        return;
    }
    let mut to_deliver: Option<(String, String, String)> = None;
    let _ = mutate_handoffs(&root_cfg.data_dir, |items| {
        if let Some(r) = items
            .iter_mut()
            .find(|r| r.to_person_id == person_id && r.decision_id.as_deref() == Some(did))
        {
            r.status = if approve { "completed" } else { "denied" }.to_string();
            r.answer = Some(outcome.to_string());
            r.updated_ms = now_millis();
            if r.wants_answer && !r.answer_delivered && !r.from_thread_id.is_empty() {
                let recipient_name = sender_display_name(root_cfg, person_id);
                let msg = format!(
                    "Handoff {} update from {} ({}): {}",
                    r.id, recipient_name, person_id, outcome
                );
                r.answer_delivered = true;
                to_deliver = Some((r.from_person_id.clone(), r.from_thread_id.clone(), msg));
            }
        }
        Ok(())
    });
    if let Some((from_pid, from_tid, msg)) = to_deliver {
        deliver_to_sender_thread(root_cfg, &from_pid, &from_tid, &msg);
    }
}

/// Called when a resumed checkpoint run completes for `recipient_person_id` on `recipient_thread_id`.
pub fn on_recipient_thread_finished(
    root_data_dir: &Path,
    recipient_person_id: &str,
    recipient_thread_id: &str,
    summary: &str,
) {
    let root_cfg = Config {
        data_dir: root_data_dir.to_path_buf(),
        workspace_dir: root_data_dir.join("workspace"),
        memory_path: root_data_dir.join("memory.md"),
        model_base_url: String::new(),
        model_id: String::new(),
        api_key: None,
    };
    let clean = tripwire::redact(summary);
    let mut to_deliver: Option<(String, String, String)> = None;
    let _ = mutate_handoffs(root_data_dir, |items| {
        if let Some(r) = items.iter_mut().find(|r| {
            r.to_person_id == recipient_person_id
                && r.recipient_thread_id.as_deref() == Some(recipient_thread_id)
                && r.status == "waiting_approval"
        }) {
            r.status = "completed".to_string();
            r.answer = Some(clean.clone());
            r.updated_ms = now_millis();
            if r.wants_answer && !r.answer_delivered && !r.from_thread_id.is_empty() {
                let recipient_name = sender_display_name(&root_cfg, recipient_person_id);
                let msg = format!(
                    "Handoff {} completed by {} ({}): {}",
                    r.id, recipient_name, recipient_person_id, clean
                );
                r.answer_delivered = true;
                to_deliver = Some((r.from_person_id.clone(), r.from_thread_id.clone(), msg));
            }
        }
        Ok(())
    });
    if let Some((from_pid, from_tid, msg)) = to_deliver {
        deliver_to_sender_thread(&root_cfg, &from_pid, &from_tid, &msg);
    }
}

/// Scoped list of handoff records visible to `viewer_person_id`.
/// Visible ONLY to sender, recipient, and admins (never unrelated coworkers).
pub fn list_handoffs_for(
    root_data_dir: &Path,
    viewer_person_id: &str,
    is_admin: bool,
) -> Vec<HandoffRecord> {
    load_handoffs(root_data_dir)
        .into_iter()
        .filter(|r| is_admin || r.from_person_id == viewer_person_id || r.to_person_id == viewer_person_id)
        .collect()
}

/// Scoped lookup of a single handoff record by id.
pub fn get_handoff_for(
    root_data_dir: &Path,
    handoff_id: &str,
    viewer_person_id: &str,
    is_admin: bool,
) -> Result<HandoffRecord, (u16, String)> {
    let items = load_handoffs(root_data_dir);
    let Some(r) = items.into_iter().find(|r| r.id == handoff_id) else {
        return Err((404, "handoff not found".to_string()));
    };
    if !is_admin && r.from_person_id != viewer_person_id && r.to_person_id != viewer_person_id {
        return Err((403, "forbidden: you are not part of this handoff".to_string()));
    }
    Ok(r)
}

/// Recipient (or admin) submits an explicit reply on a handoff, delivering back to sender's thread.
pub fn reply_to_handoff(
    root_cfg: &Config,
    handoff_id: &str,
    responder_person_id: &str,
    is_admin: bool,
    answer: &str,
    status_override: Option<&str>,
) -> Result<HandoffRecord, (u16, String)> {
    let clean_answer = answer.trim();
    if clean_answer.is_empty() {
        return Err((400, "answer is required".to_string()));
    }
    let next_status = match status_override.unwrap_or("completed") {
        "completed" => "completed",
        "denied" => "denied",
        other => return Err((400, format!("invalid status '{other}'"))),
    };
    let mut updated_rec: Option<HandoffRecord> = None;
    let mut to_deliver: Option<(String, String, String)> = None;
    let res = mutate_handoffs(&root_cfg.data_dir, |items| {
        let Some(r) = items.iter_mut().find(|r| r.id == handoff_id) else {
            return Err("__404__handoff not found".to_string());
        };
        if !is_admin && r.to_person_id != responder_person_id {
            return Err("__403__forbidden: only the recipient or an admin can reply to this handoff".to_string());
        }
        r.status = next_status.to_string();
        r.answer = Some(clean_answer.to_string());
        r.updated_ms = now_millis();
        if r.wants_answer && !r.answer_delivered && !r.from_thread_id.is_empty() {
            let name = sender_display_name(root_cfg, &r.to_person_id);
            let msg = format!(
                "Handoff {} reply from {} ({}): {}",
                r.id, name, r.to_person_id, clean_answer
            );
            r.answer_delivered = true;
            to_deliver = Some((r.from_person_id.clone(), r.from_thread_id.clone(), msg));
        }
        updated_rec = Some(r.clone());
        Ok(())
    });
    if let Err(e) = res {
        if let Some(msg) = e.strip_prefix("__404__") {
            return Err((404, msg.to_string()));
        }
        if let Some(msg) = e.strip_prefix("__403__") {
            return Err((403, msg.to_string()));
        }
        return Err((500, e));
    }
    if let Some((from_pid, from_tid, msg)) = to_deliver {
        deliver_to_sender_thread(root_cfg, &from_pid, &from_tid, &msg);
    }
    updated_rec.ok_or_else(|| (500, "missing updated handoff".to_string()))
}

/// Desk mail routing caller: enforces hop guard (`hops == 0` for routing) and
/// records routed mail handoffs in the single `<root_data_dir>/company/handoffs.json`
/// audit log so there is one unified handoff/routing mechanism (`docs/SINGLE-WAY.md`).
#[allow(clippy::too_many_arguments)]
pub fn route_mail_handoff(
    root: &Config,
    mail_id: &str,
    from_addr: &str,
    to_addr: &str,
    subject: &str,
    from_person_id: Option<&str>,
    to_person_id: Option<&str>,
    action: &str,
    reason: &str,
    matched: &[String],
    fyi: &[String],
    hops: i64,
) -> Result<Option<String>, String> {
    if hops > 0 || action != "routed" {
        return Ok(None);
    }
    let Some(to_id) = to_person_id.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let from_id = from_person_id.filter(|s| !s.is_empty()).unwrap_or("external");
    if from_id == to_id {
        return Ok(None);
    }
    let handoff_id = next_handoff_id();
    let ts = now_millis();
    let rec = HandoffRecord {
        id: handoff_id.clone(),
        kind: "mail_route".to_string(),
        ts_ms: ts,
        updated_ms: ts,
        from_person_id: from_id.to_string(),
        from_thread_id: String::new(),
        to_person_id: to_id.to_string(),
        to_spec: to_id.to_string(),
        task: subject.to_string(),
        task_sig: normalize_task_sig(subject),
        attachments: Vec::new(),
        wants_answer: false,
        hop_count: (hops.max(0) as u32) + 1,
        chain: vec![from_id.to_string(), to_id.to_string()],
        root_handoff_id: handoff_id.clone(),
        parent_handoff_id: None,
        status: "completed".to_string(),
        recipient_thread_id: None,
        decision_id: None,
        answer: Some(reason.to_string()),
        answer_delivered: false,
        error: None,
        meta: json!({
            "mail_id": mail_id,
            "from": from_addr,
            "to": to_addr,
            "matched": matched,
            "fyi": fyi,
            "hops": hops + 1,
        }),
    };
    mutate_handoffs(&root.data_dir, |items| {
        items.push(rec);
        Ok(())
    })?;
    Ok(Some(handoff_id))
}
