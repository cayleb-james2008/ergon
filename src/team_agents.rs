//! Multiplayer Team Agents (`team_agents.rs`).
//!
//! Models governed team assistants with 4 archetypes (`expert`, `common_work`,
//! `bridge`, `coordinator`), 3-tier sharing dial (`private`, `shared_knowledge`,
//! `shared_agent`), mandatory `human_owner_id`, machine-enforced `donts_policy`,
//! and fail-closed peer-cannot-grant-privilege checks. Stored in
//! `<root_data_dir>/company/team_agents.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::{contains_host_path, str_array};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static AGENT_LOCK: Mutex<()> = Mutex::new(());
static AGENT_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn team_agents_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("team_agents.json")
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
        Some(Self {
            id,
            name,
            archetype: v["archetype"].as_str().unwrap_or("common_work").to_string(),
            sharing_tier: v["sharing_tier"].as_str().unwrap_or("private").to_string(),
            human_owner_id,
            human_owner_name: v["human_owner_name"].as_str().unwrap_or("").to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            capabilities: str_array(&v["capabilities"]),
            member_ids: str_array(&v["member_ids"]),
            donts_policy: DontsPolicy::from_json(&v["donts_policy"]),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_agent_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = AGENT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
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
        "expert" => Ok("expert"),
        "" | "common_work" => Ok("common_work"),
        "bridge" => Ok("bridge"),
        "coordinator" => Ok("coordinator"),
        other => Err(format!(
            "unsupported archetype '{other}': expected expert, common_work, bridge, or coordinator"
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

pub fn list_team_agents(root_data_dir: &Path, caller_person_id: &str, is_admin: bool) -> Vec<TeamAgent> {
    with_agent_lock(|| load_agents_unlocked(root_data_dir))
        .into_iter()
        .filter(|a| {
            is_admin
                || a.sharing_tier != "private"
                || a.human_owner_id == caller_person_id
                || a.member_ids.iter().any(|m| m == caller_person_id)
        })
        .collect()
}

pub fn create_team_agent(
    root_data_dir: &Path,
    owner_person: &crate::Person,
    payload: &Value,
) -> Result<TeamAgent, String> {
    let name = clean_text("name", payload["name"].as_str().unwrap_or(""), 80)?;
    let archetype = normalize_archetype(payload["archetype"].as_str().unwrap_or("common_work"))?;
    let sharing_tier = normalize_sharing_tier(payload["sharing_tier"].as_str().unwrap_or("private"))?;
    let owner_id = payload["human_owner_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&owner_person.id);
    if owner_id.is_empty() {
        return Err("human_owner_id is required".to_string());
    }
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
        description,
        capabilities,
        member_ids: vec![owner_id.to_string()],
        donts_policy,
        created_ms: now_ms,
        updated_ms: now_ms,
    };

    with_agent_lock(|| {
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
    with_agent_lock(|| {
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
    with_agent_lock(|| {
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

/// Machine-enforced runtime `donts_policy` check before a Team Agent emits an
/// action or shared message.
pub fn enforce_agent_action_policy(
    agent: &TeamAgent,
    text: &str,
    is_shared_channel: bool,
) -> Result<(), String> {
    let low = text.to_ascii_lowercase();
    let audit = crate::quality_bar::evaluate_deslop_and_boundaries(text, is_shared_channel);
    if agent.donts_policy.block_private_leakage
        && audit
            .findings
            .iter()
            .any(|f| matches!(f.kind.as_str(), "secret_leak" | "host_path" | "private_note_leak"))
    {
        return Err(
            "blocked by donts_policy: private note, host path, or secret pattern detected"
                .to_string(),
        );
    }
    if agent.donts_policy.block_external_commitments
        && audit
            .findings
            .iter()
            .any(|f| f.kind == "multiplayer_commitment")
    {
        return Err(
            "blocked by donts_policy: unauthorized external commitment requires human owner approval"
                .to_string(),
        );
    }
    if agent.donts_policy.block_dispute_resolution {
        const DISPUTE_PHRASES: &[&str] = &[
            "i decide the dispute",
            "ruling in favor of",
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
                "description": "Coordinates vendor intake handoffs"
            }),
        )
        .unwrap();
        assert_eq!(agent.human_owner_id, "maya");

        // Machine-enforced donts_policy blocks unauthorized commitments & dispute resolution.
        assert!(enforce_agent_action_policy(&agent, "I wired $5000 to vendor.", true).is_err());
        assert!(enforce_agent_action_policy(&agent, "I decide the dispute in favor of Alice.", true).is_err());
        assert!(enforce_agent_action_policy(&agent, "Vendor intake packet is ready for review [ops.md:L4].", true).is_ok());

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
