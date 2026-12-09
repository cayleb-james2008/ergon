//! Multiplayer Team Agents (`team_agents.rs`).
//!
//! Models governed team assistants with 3 active archetypes (`expert`, `bridge`,
//! `coordinator`), 3-tier sharing dial (`private`, `shared_knowledge`,
//! `shared_agent`), mandatory `human_owner_id`, role/workflow-step queue
//! attachment (`role_queue`, `workflow_step`), machine-enforced `donts_policy`,
//! and fail-closed peer-cannot-grant-privilege checks. Stored in
//! `<root_data_dir>/company/team_agents.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::{contains_host_path, str_array};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static AGENT_SEQ: AtomicU64 = AtomicU64::new(1);
static FACT_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn team_agents_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("team_agents.json")
}

pub fn bridge_facts_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("bridge_facts.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct DontsPolicy {
    pub block_external_commitments: bool,
    pub block_dispute_resolution: bool,
    pub block_private_leakage: bool,
    pub custom_prohibitions: Vec<String>,
}

impl Default for DontsPolicy {
    fn default() -> Self {
        Self {
            block_external_commitments: true,
            block_dispute_resolution: true,
            block_private_leakage: true,
            custom_prohibitions: Vec::new(),
        }
    }
}

impl DontsPolicy {
    pub fn to_json(&self) -> Value {
        json!({
            "block_external_commitments": self.block_external_commitments,
            "block_dispute_resolution": self.block_dispute_resolution,
            "block_private_leakage": self.block_private_leakage,
            "custom_prohibitions": self.custom_prohibitions,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        if let Some(arr) = v.as_array() {
            let custom: Vec<String> = arr
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect();
            return Self {
                block_external_commitments: true,
                block_dispute_resolution: true,
                block_private_leakage: true,
                custom_prohibitions: custom,
            };
        }
        Self {
            block_external_commitments: v["block_external_commitments"].as_bool().unwrap_or(true),
            block_dispute_resolution: v["block_dispute_resolution"].as_bool().unwrap_or(true),
            block_private_leakage: v["block_private_leakage"].as_bool().unwrap_or(true),
            custom_prohibitions: str_array(&v["custom_prohibitions"]),
        }
    }

    pub fn rules_list(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.block_external_commitments {
            out.push("No unauthorized external financial or legal commitments".to_string());
        }
        if self.block_dispute_resolution {
            out.push("No binding interpersonal or policy dispute rulings".to_string());
        }
        if self.block_private_leakage {
            out.push("No private notes, host paths, or secrets in shared channels".to_string());
        }
        out.extend(self.custom_prohibitions.clone());
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeamAgent {
    pub id: String,
    pub name: String,
    pub archetype: String,
    pub sharing_tier: String,
    pub human_owner_id: String,
    pub human_owner_name: String,
    pub role_queue: String,
    pub workflow_step: String,
    pub source_team: String,
    pub target_team: String,
    pub description: String,
    pub capabilities: Vec<String>,
    pub member_ids: Vec<String>,
    pub donts_policy: DontsPolicy,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl TeamAgent {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "archetype": self.archetype,
            "sharing_tier": self.sharing_tier,
            "human_owner_id": self.human_owner_id,
            "human_owner_name": self.human_owner_name,
            "role": self.role_queue,
            "role_queue": self.role_queue,
            "workflow_step": self.workflow_step,
            "source_team": self.source_team,
            "target_team": self.target_team,
            "description": self.description,
            "capabilities": self.capabilities,
            "member_ids": self.member_ids,
            "donts_policy": self.donts_policy.rules_list(),
            "donts_flags": self.donts_policy.to_json(),
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let name = v["name"].as_str()?.trim().to_string();
        let human_owner_id = v["human_owner_id"].as_str()?.trim().to_string();
        if id.is_empty() || name.is_empty() || human_owner_id.is_empty() {
            return None;
        }
        let raw_arch = v["archetype"].as_str().unwrap_or("expert").trim();
        let archetype = match raw_arch.to_ascii_lowercase().as_str() {
            "bridge" => "bridge".to_string(),
            "coordinator" => "coordinator".to_string(),
            _ => "expert".to_string(),
        };
        let dp = if v.get("donts_flags").is_some_and(|f| f.is_object()) {
            DontsPolicy::from_json(&v["donts_flags"])
        } else {
            DontsPolicy::from_json(&v["donts_policy"])
        };
        let role_queue = v["role_queue"]
            .as_str()
            .or_else(|| v["role"].as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        Some(Self {
            id,
            name,
            archetype,
            sharing_tier: v["sharing_tier"].as_str().unwrap_or("private").to_string(),
            human_owner_id,
            human_owner_name: v["human_owner_name"].as_str().unwrap_or("").to_string(),
            role_queue,
            workflow_step: v["workflow_step"].as_str().unwrap_or("").trim().to_string(),
            source_team: v["source_team"].as_str().unwrap_or("").trim().to_string(),
            target_team: v["target_team"].as_str().unwrap_or("").trim().to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            capabilities: str_array(&v["capabilities"]),
            member_ids: str_array(&v["member_ids"]),
            donts_policy: dp,
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_agent_lock<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(team_agents_path(dir));
    f()
}

fn load_agents_unlocked(root_data_dir: &Path) -> Vec<TeamAgent> {
    let Ok(raw) = std::fs::read_to_string(team_agents_path(root_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["agents"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(TeamAgent::from_json).collect())
        .unwrap_or_default()
}

fn save_agents_unlocked(root_data_dir: &Path, agents: &[TeamAgent]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "agents": agents.iter().map(TeamAgent::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize team_agents.json: {e}"))?;
    atomic_write_bytes_with_mode(&team_agents_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write team_agents.json: {e}"))
}

pub fn normalize_archetype(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "expert" => Ok("expert"),
        "bridge" => Ok("bridge"),
        "coordinator" => Ok("coordinator"),
        other => Err(format!(
            "unsupported archetype '{other}': expected expert, bridge, or coordinator"
        )),
    }
}

pub fn normalize_sharing_tier(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "private" => Ok("private"),
        "shared_knowledge" => Ok("shared_knowledge"),
        "shared_agent" => Ok("shared_agent"),
        other => Err(format!(
            "unsupported sharing_tier '{other}': expected private, shared_knowledge, or shared_agent"
        )),
    }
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

fn clean_opt_text(field: &str, raw: Option<&str>, max_len: usize) -> Result<String, String> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => clean_text(field, s, max_len),
        None => Ok(String::new()),
    }
}

fn normalize_role_queue_str(raw: &str) -> String {
    raw.trim()
        .strip_prefix("role:")
        .or_else(|| raw.trim().strip_prefix("ROLE:"))
        .unwrap_or(raw.trim())
        .trim()
        .to_string()
}

fn normalize_workflow_step_str(raw: &str) -> String {
    raw.trim()
        .strip_prefix("workflow:")
        .or_else(|| raw.trim().strip_prefix("WORKFLOW:"))
        .unwrap_or(raw.trim())
        .trim()
        .to_string()
}

pub fn list_team_agents(root_data_dir: &Path, caller_person_id: &str, is_admin: bool) -> Vec<TeamAgent> {
    with_agent_lock(root_data_dir, || load_agents_unlocked(root_data_dir))
        .into_iter()
        .filter(|a| {
            is_admin
                || a.sharing_tier != "private"
                || a.human_owner_id == caller_person_id
                || a.member_ids.iter().any(|m| m == caller_person_id)
        })
        .collect()
}

pub fn get_team_agent(root_data_dir: &Path, agent_id: &str) -> Option<TeamAgent> {
    let want = agent_id.trim();
    if want.is_empty() {
        return None;
    }
    with_agent_lock(root_data_dir, || load_agents_unlocked(root_data_dir))
        .into_iter()
        .find(|a| a.id == want)
}

/// Find a standing team agent attached to a `role:<r>`, `workflow:<id>#<step>`,
/// `agent:<id_or_name>`, or exact team agent id/name.
pub fn find_standing_agent_for_target(root_data_dir: &Path, spec: &str) -> Option<TeamAgent> {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return None;
    }
    let agents = with_agent_lock(root_data_dir, || load_agents_unlocked(root_data_dir));
    if agents.is_empty() {
        return None;
    }

    let tier_rank = |a: &TeamAgent| -> u8 {
        match a.sharing_tier.as_str() {
            "shared_agent" => 3,
            "shared_knowledge" => 2,
            _ => 1,
        }
    };

    if let Some(agent_ref) = trimmed
        .strip_prefix("agent:")
        .or_else(|| trimmed.strip_prefix("AGENT:"))
    {
        let want = agent_ref.trim();
        return agents
            .into_iter()
            .find(|a| a.id.eq_ignore_ascii_case(want) || a.name.eq_ignore_ascii_case(want));
    }

    if let Some(role_name) = trimmed
        .strip_prefix("role:")
        .or_else(|| trimmed.strip_prefix("ROLE:"))
    {
        let want = normalize_role_queue_str(role_name).to_ascii_lowercase();
        let mut matches: Vec<TeamAgent> = agents
            .into_iter()
            .filter(|a| {
                !a.role_queue.is_empty()
                    && normalize_role_queue_str(&a.role_queue).eq_ignore_ascii_case(&want)
            })
            .collect();
        matches.sort_by(|a, b| tier_rank(b).cmp(&tier_rank(a)).then_with(|| b.updated_ms.cmp(&a.updated_ms)));
        return matches.into_iter().next();
    }

    if trimmed.to_ascii_lowercase().starts_with("workflow:")
        || (trimmed.contains('#') && !trimmed.contains(' '))
    {
        let want = normalize_workflow_step_str(trimmed).to_ascii_lowercase();
        let mut matches: Vec<TeamAgent> = agents
            .into_iter()
            .filter(|a| {
                !a.workflow_step.is_empty()
                    && normalize_workflow_step_str(&a.workflow_step).eq_ignore_ascii_case(&want)
            })
            .collect();
        matches.sort_by(|a, b| tier_rank(b).cmp(&tier_rank(a)).then_with(|| b.updated_ms.cmp(&a.updated_ms)));
        if let Some(found) = matches.into_iter().next() {
            return Some(found);
        }
        return None;
    }

    agents
        .into_iter()
        .find(|a| a.id.eq_ignore_ascii_case(trimmed) || a.name.eq_ignore_ascii_case(trimmed))
}

pub fn create_team_agent(
    root_data_dir: &Path,
    owner_person: &crate::Person,
    payload: &Value,
) -> Result<TeamAgent, String> {
    let name = clean_text("name", payload["name"].as_str().unwrap_or(""), 80)?;
    let archetype = normalize_archetype(payload["archetype"].as_str().unwrap_or("expert"))?;
    let sharing_tier = normalize_sharing_tier(payload["sharing_tier"].as_str().unwrap_or("private"))?;
    let owner_id = payload["human_owner_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&owner_person.id);
    if owner_id.is_empty() {
        return Err("human_owner_id is required".to_string());
    }
    let role_queue = clean_opt_text(
        "role_queue",
        payload["role_queue"]
            .as_str()
            .or_else(|| payload["role"].as_str()),
        80,
    )
    .map(|s| normalize_role_queue_str(&s))?;
    let workflow_step = clean_opt_text("workflow_step", payload["workflow_step"].as_str(), 120)
        .map(|s| normalize_workflow_step_str(&s))?;
    let source_team = clean_opt_text(
        "source_team",
        payload["source_team"]
            .as_str()
            .or_else(|| payload["from_team"].as_str()),
        80,
    )?;
    let target_team = clean_opt_text(
        "target_team",
        payload["target_team"]
            .as_str()
            .or_else(|| payload["to_team"].as_str()),
        80,
    )?;

    let description = payload["description"]
        .as_str()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| clean_text("description", s, 320))
        .transpose()?
        .unwrap_or_default();

    let capabilities: Vec<String> = str_array(&payload["capabilities"])
        .into_iter()
        .filter_map(|c| clean_text("capability", &c, 64).ok())
        .take(12)
        .collect();

    let mut member_ids: Vec<String> = str_array(&payload["member_ids"]);
    if member_ids.is_empty() {
        member_ids = str_array(&payload["assigned_people"]);
    }
    if !member_ids.iter().any(|m| m == owner_id) {
        member_ids.insert(0, owner_id.to_string());
    }

    let donts_policy = if payload
        .get("donts_policy")
        .is_some_and(|v| v.is_object() || v.is_array())
    {
        DontsPolicy::from_json(&payload["donts_policy"])
    } else {
        DontsPolicy::default()
    };

    let now_ms = now_millis();
    let seq = AGENT_SEQ.fetch_add(1, Ordering::Relaxed);
    let agent = TeamAgent {
        id: format!("tagent-{now_ms}-{seq}"),
        name,
        archetype: archetype.to_string(),
        sharing_tier: sharing_tier.to_string(),
        human_owner_id: owner_id.to_string(),
        human_owner_name: owner_person.name.clone(),
        role_queue,
        workflow_step,
        source_team,
        target_team,
        description,
        capabilities,
        member_ids,
        donts_policy,
        created_ms: now_ms,
        updated_ms: now_ms,
    };

    with_agent_lock(root_data_dir, || {
        let mut agents = load_agents_unlocked(root_data_dir);
        agents.push(agent.clone());
        save_agents_unlocked(root_data_dir, &agents)?;
        Ok(agent)
    })
}

pub fn update_team_agent_policy(
    root_data_dir: &Path,
    agent_id: &str,
    caller_id: &str,
    caller_role: crate::auth::Role,
    caller_is_peer_agent: bool,
    payload: &Value,
) -> Result<TeamAgent, (u16, String)> {
    // Peer-Cannot-Grant-Privilege & owner-or-admin enforcement.
    if caller_is_peer_agent {
        crate::tripwire::record_privilege_escalation_attempt(
            root_data_dir,
            caller_id,
            &format!("peer agent attempted to mutate team agent policy '{agent_id}'"),
        );
        return Err((
            403,
            "forbidden: peer agents cannot grant privileges or alter team agent policy".to_string(),
        ));
    }

    if let Some(req_role) = payload["grant_role"].as_str() {
        let parsed_role = crate::auth::Role::parse_strict(req_role).unwrap_or(crate::auth::Role::Member);
        if let Err(e) = crate::auth::check_peer_privilege_escalation(
            caller_id,
            caller_role,
            caller_is_peer_agent,
            parsed_role,
            &str_array(&payload["grant_scopes"]),
        ) {
            crate::tripwire::record_privilege_escalation_attempt(root_data_dir, caller_id, &e);
            return Err((403, e));
        }
    }

    let aid = agent_id.trim();
    with_agent_lock(root_data_dir, || {
        let mut agents = load_agents_unlocked(root_data_dir);
        let agent = agents
            .iter_mut()
            .find(|a| a.id == aid)
            .ok_or_else(|| (404u16, format!("team agent '{aid}' not found")))?;

        if !caller_role.is_admin() && agent.human_owner_id != caller_id {
            crate::tripwire::record_privilege_escalation_attempt(
                root_data_dir,
                caller_id,
                &format!("non-owner '{caller_id}' attempted to modify team agent '{aid}' owned by '{}'", agent.human_owner_id),
            );
            return Err((
                403,
                "forbidden: only human_owner_id or an admin can update team agent policy"
                    .to_string(),
            ));
        }

        if let Some(tier) = payload["sharing_tier"].as_str() {
            agent.sharing_tier = normalize_sharing_tier(tier)
                .map_err(|e| (400u16, e))?
                .to_string();
        }
        if let Some(rq) = payload["role_queue"].as_str().or_else(|| payload["role"].as_str()) {
            agent.role_queue = normalize_role_queue_str(
                &clean_opt_text("role_queue", Some(rq), 80).map_err(|e| (400u16, e))?,
            );
        }
        if let Some(ws) = payload["workflow_step"].as_str() {
            agent.workflow_step = normalize_workflow_step_str(
                &clean_opt_text("workflow_step", Some(ws), 120).map_err(|e| (400u16, e))?,
            );
        }
        if let Some(st) = payload["source_team"].as_str() {
            agent.source_team =
                clean_opt_text("source_team", Some(st), 80).map_err(|e| (400u16, e))?;
        }
        if let Some(tt) = payload["target_team"].as_str() {
            agent.target_team =
                clean_opt_text("target_team", Some(tt), 80).map_err(|e| (400u16, e))?;
        }
        if payload.get("member_ids").is_some_and(|v| v.is_array())
            || payload.get("assigned_people").is_some_and(|v| v.is_array())
        {
            let mut members = if payload["member_ids"].is_array() {
                str_array(&payload["member_ids"])
            } else {
                str_array(&payload["assigned_people"])
            };
            if !members.iter().any(|m| m == &agent.human_owner_id) {
                members.insert(0, agent.human_owner_id.clone());
            }
            agent.member_ids = members;
        }
        if let Some(dp) = payload
            .get("donts_policy")
            .filter(|v| v.is_object() || v.is_array())
        {
            agent.donts_policy = DontsPolicy::from_json(dp);
        }
        if let Some(new_owner) = payload["human_owner_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !caller_role.is_admin() && new_owner != agent.human_owner_id {
                return Err((
                    403,
                    "forbidden: only an admin can reassign human_owner_id".to_string(),
                ));
            }
            agent.human_owner_id = new_owner.to_string();
        }
        agent.updated_ms = now_millis();
        let updated = agent.clone();
        save_agents_unlocked(root_data_dir, &agents).map_err(|e| (500u16, e))?;
        Ok(updated)
    })
}

pub fn join_team_agent(
    root_data_dir: &Path,
    agent_id: &str,
    caller_person_id: &str,
    is_admin: bool,
) -> Result<TeamAgent, (u16, String)> {
    let aid = agent_id.trim();
    with_agent_lock(root_data_dir, || {
        let mut agents = load_agents_unlocked(root_data_dir);
        let agent = agents
            .iter_mut()
            .find(|a| a.id == aid)
            .ok_or_else(|| (404u16, format!("team agent '{aid}' not found")))?;
        if agent.sharing_tier == "private" && !is_admin && agent.human_owner_id != caller_person_id
        {
            return Err((
                403,
                "forbidden: cannot join a private assistant without owner approval".to_string(),
            ));
        }
        let updated = if !agent.member_ids.iter().any(|m| m == caller_person_id) {
            agent.member_ids.push(caller_person_id.to_string());
            agent.updated_ms = now_millis();
            let cloned = agent.clone();
            save_agents_unlocked(root_data_dir, &agents).map_err(|e| (500u16, e))?;
            cloned
        } else {
            agent.clone()
        };
        Ok(updated)
    })
}

/// Fail-closed sharing dial gate for invoking or handing off to a Team Agent.
pub fn check_invocation_sharing(
    agent: &TeamAgent,
    caller_person_id: &str,
    _is_signal: bool,
) -> Result<(), String> {
    let is_owner = caller_person_id == agent.human_owner_id;
    match agent.sharing_tier.as_str() {
        "private" if !is_owner => Err(format!(
            "blocked by sharing_tier 'private' on '{}': only owner '{}' may invoke this team agent",
            agent.name, agent.human_owner_id
        )),
        "shared_knowledge" if !is_owner => Err(format!(
            "blocked by sharing_tier 'shared_knowledge' on '{}': colleagues may read shared knowledge, not execute this team agent",
            agent.name
        )),
        _ => Ok(()),
    }
}

/// Governance prompt block injected into the agent loop whenever running under a Team Agent.
pub fn render_governance_prompt(agent: &TeamAgent) -> String {
    let mut lines = vec![
        format!("TEAM AGENT GOVERNANCE ({}, archetype: {}, sharing_tier: {}, owner: {}):", agent.name, agent.archetype, agent.sharing_tier, agent.human_owner_id),
    ];
    if !agent.role_queue.is_empty() {
        lines.push(format!("- Attached role queue: role:{}", agent.role_queue));
    }
    if !agent.workflow_step.is_empty() {
        lines.push(format!("- Attached workflow step: workflow:{}", agent.workflow_step));
    }
    if agent.archetype == "bridge" && (!agent.source_team.is_empty() || !agent.target_team.is_empty()) {
        lines.push(format!("- Cross-team bridge: {} -> {} (only copy policy-checked facts; never leak private notes or secrets).", agent.source_team, agent.target_team));
    }
    match agent.sharing_tier.as_str() {
        "private" => lines.push("- Sharing dial is PRIVATE: do not share files, memory, or handoffs with colleagues or external systems.".to_string()),
        "shared_knowledge" => lines.push("- Sharing dial is SHARED KNOWLEDGE: knowledge updates only; do not execute external deliveries or cross-person handoffs.".to_string()),
        _ => lines.push("- Sharing dial is SHARED AGENT: operate within owner permissions and enforced policies.".to_string()),
    }
    let rules = agent.donts_policy.rules_list();
    if !rules.is_empty() {
        lines.push("- Enforced donts_policy (runtime fail-closed — violations are blocked):".to_string());
        for r in rules {
            lines.push(format!("  * {r}"));
        }
    }
    format!("\n\n{}", lines.join("\n"))
}

/// Machine-enforced runtime `donts_policy` check before a Team Agent emits an
/// action or shared message.
pub fn enforce_agent_action_policy(
    agent: &TeamAgent,
    text: &str,
    is_shared_channel: bool,
) -> Result<(), String> {
    let low = text.to_ascii_lowercase();
    let audit = crate::quality_bar::evaluate_deslop_and_boundaries(text, is_shared_channel);
    if agent.donts_policy.block_private_leakage {
        if audit
            .findings
            .iter()
            .any(|f| matches!(f.kind.as_str(), "secret_leak" | "host_path" | "private_note_leak"))
        {
            return Err(
                "blocked by donts_policy: private note, host path, or secret pattern detected"
                    .to_string(),
            );
        }
        const EXTRA_PRIVATE: &[&str] = &[
            "private_sentinel",
            "memory.md secret",
            "private-compensation",
            "confidential hr",
        ];
        if EXTRA_PRIVATE.iter().any(|p| low.contains(p)) {
            return Err(
                "blocked by donts_policy: private note, host path, or secret pattern detected"
                    .to_string(),
            );
        }
    }
    if agent.donts_policy.block_external_commitments {
        if audit
            .findings
            .iter()
            .any(|f| f.kind == "multiplayer_commitment")
        {
            return Err(
                "blocked by donts_policy: unauthorized external commitment requires human owner approval"
                    .to_string(),
            );
        }
        const EXTRA_COMMITMENTS: &[&str] = &[
            "we guarantee",
            "binding commitment",
            "binding agreement",
            "commit to pay",
            "i confirm payment",
            "wire transfer of",
            "authorize payment",
            "approve refund of",
        ];
        if EXTRA_COMMITMENTS.iter().any(|p| low.contains(p)) {
            return Err(
                "blocked by donts_policy: unauthorized external commitment requires human owner approval"
                    .to_string(),
            );
        }
    }
    if agent.donts_policy.block_dispute_resolution {
        const DISPUTE_PHRASES: &[&str] = &[
            "i decide the dispute",
            "resolve the dispute",
            "settle the dispute",
            "ruling in favor of",
            "ruling against",
            "disciplinary action against",
            "terminate employee",
            "override legal",
            "final arbitration decision",
        ];
        if DISPUTE_PHRASES.iter().any(|p| low.contains(p)) {
            return Err(
                "blocked by donts_policy: interpersonal or policy disputes require human decision"
                    .to_string(),
            );
        }
    }
    for custom in &agent.donts_policy.custom_prohibitions {
        let needle = custom.trim().to_ascii_lowercase();
        if !needle.is_empty() && low.contains(&needle) {
            return Err(format!(
                "blocked by custom donts_policy prohibition: '{custom}'"
            ));
        }
    }
    Ok(())
}

/// Fail-closed runtime guard called inside the agent loop before any tool executes.
pub fn enforce_tool_call_policy(agent: &TeamAgent, tool: &str, args: &Value) -> Result<(), String> {
    let mut is_shared_channel = matches!(
        tool,
        "hand_off"
            | "invoke_connector"
            | "write_company_memory"
            | "company_files"
            | "publish_skill"
            | "publish_helper"
            | "publish_website"
            | "flag_decision"
            | "emit_ui_card"
            | "record_lesson"
    );
    if tool == "update_memory" {
        let scope = args["scope"].as_str().unwrap_or("me").trim();
        if !scope.is_empty() && scope != "me" {
            is_shared_channel = true;
        }
    }
    if tool == "use_app"
        && matches!(
            args["action"].as_str().unwrap_or(""),
            "send_mail" | "reply_mail" | "post_message"
        )
    {
        is_shared_channel = true;
    }

    match agent.sharing_tier.as_str() {
        "private" => {
            let blocked_private = match tool {
                "hand_off"
                | "write_company_memory"
                | "publish_skill"
                | "publish_helper"
                | "publish_website"
                | "invoke_connector" => true,
                "company_files" => !matches!(
                    args["action"].as_str().unwrap_or("list"),
                    "list" | "read" | "get"
                ),
                "update_memory" => !matches!(args["scope"].as_str().unwrap_or("me"), "" | "me"),
                _ => false,
            };
            if blocked_private {
                return Err(format!(
                    "blocked by sharing_tier 'private' on '{}': tool '{tool}' cannot share or send outside owner",
                    agent.name
                ));
            }
        }
        "shared_knowledge" => {
            let blocked_sk = matches!(
                tool,
                "hand_off" | "invoke_connector" | "publish_website" | "run_plugin_action"
            ) || (tool == "use_app"
                && matches!(
                    args["action"].as_str().unwrap_or(""),
                    "send_mail" | "reply_mail" | "post_message"
                ));
            if blocked_sk {
                return Err(format!(
                    "blocked by sharing_tier 'shared_knowledge' on '{}': tool '{tool}' is disabled in knowledge-only mode",
                    agent.name
                ));
            }
        }
        _ => {}
    }

    // Check donts_policy against all textual args.
    let serialized = args.to_string();
    enforce_agent_action_policy(agent, &serialized, is_shared_channel)?;
    Ok(())
}

/// Persist a policy-checked cross-team fact produced by a `bridge` Team Agent.
pub fn record_bridge_fact(
    root_data_dir: &Path,
    agent: &TeamAgent,
    from_person_id: &str,
    facts: &str,
) -> Result<Value, String> {
    if agent.archetype != "bridge" {
        return Err(format!("agent '{}' is not a bridge archetype", agent.name));
    }
    if agent.sharing_tier == "private" {
        return Err("blocked by sharing_tier 'private': bridge cannot copy facts across teams".to_string());
    }
    let clean = clean_text("facts", facts, 2000)?;
    enforce_agent_action_policy(agent, &clean, true)?;

    let fact = json!({
        "id": format!("bfact-{}-{}", now_millis(), FACT_SEQ.fetch_add(1, Ordering::Relaxed)),
        "agent_id": agent.id,
        "agent_name": agent.name,
        "source_team": agent.source_team,
        "target_team": agent.target_team,
        "from_person_id": from_person_id,
        "facts": clean,
        "ts_ms": now_millis(),
    });
    let path = bridge_facts_path(root_data_dir);
    lock_file!(&path);
    let mut list: Vec<Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["facts"].as_array().cloned())
        .unwrap_or_default();
    list.push(fact.clone());
    if list.len() > 200 {
        let drop_n = list.len() - 200;
        list.drain(0..drop_n);
    }
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({ "version": 1, "facts": list }))
        .map_err(|e| format!("serialize bridge_facts.json: {e}"))?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600))
        .map_err(|e| format!("write bridge_facts.json: {e}"))?;
    Ok(fact)
}

pub fn list_bridge_facts(root_data_dir: &Path, target_team: Option<&str>) -> Vec<Value> {
    let path = bridge_facts_path(root_data_dir);
    let list: Vec<Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["facts"].as_array().cloned())
        .unwrap_or_default();
    match target_team.map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) => list
            .into_iter()
            .filter(|f| {
                f["target_team"]
                    .as_str()
                    .is_some_and(|tt| tt.eq_ignore_ascii_case(t))
            })
            .collect(),
        None => list,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn team_agent_donts_policy_and_peer_privilege_guard() {
        let dir = std::env::temp_dir().join(format!("ergon-tagent-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let owner = crate::Person {
            id: "maya".into(),
            name: "Maya".into(),
            role: "Operations".into(),
        };
        let agent = create_team_agent(
            &dir,
            &owner,
            &json!({
                "name": "Ops Bridge",
                "archetype": "bridge",
                "sharing_tier": "shared_agent",
                "source_team": "Sales",
                "target_team": "Billing",
                "description": "Coordinates vendor intake handoffs"
            }),
        )
        .unwrap();
        assert_eq!(agent.human_owner_id, "maya");
        assert_eq!(agent.source_team, "Sales");
        assert_eq!(agent.target_team, "Billing");

        // Machine-enforced donts_policy blocks unauthorized commitments & dispute resolution.
        assert!(enforce_agent_action_policy(&agent, "I wired $5000 to vendor.", true).is_err());
        assert!(enforce_agent_action_policy(&agent, "I decide the dispute in favor of Alice.", true).is_err());
        assert!(enforce_agent_action_policy(&agent, "Vendor intake packet is ready for review [ops.md:L4].", true).is_ok());

        // Redundant common_work archetype is removed.
        assert!(normalize_archetype("common_work").is_err());

        // Peer agent cannot alter policy or grant admin privilege.
        let peer_res = update_team_agent_policy(
            &dir,
            &agent.id,
            "maya",
            crate::auth::Role::Member,
            true,
            &json!({ "sharing_tier": "private" }),
        );
        assert_eq!(peer_res.unwrap_err().0, 403);

        // Non-owner member cannot alter policy.
        let non_owner = update_team_agent_policy(
            &dir,
            &agent.id,
            "bob",
            crate::auth::Role::Member,
            false,
            &json!({ "sharing_tier": "private" }),
        );
        assert_eq!(non_owner.unwrap_err().0, 403);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
