//! 6-Dimension Readiness Scorecard & Team Champions (`readiness.rs`).
//!
//! Computes deterministic `0..=100` company readiness across 6 institutional
//! dimensions (`context_readiness`, `verification_contracts`, `skill_coverage`,
//! `runtime_guardrails`, `cost_and_routing`, `autonomous_loops`) and manages
//! Team Champions in `<root_data_dir>/company/champions.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static CHAMP_LOCK: Mutex<()> = Mutex::new(());
static CHAMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn champions_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("champions.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct TeamChampion {
    pub id: String,
    pub person_id: String,
    pub name: String,
    pub department: String,
    pub focus_area: String,
    pub impact_note: String,
    pub office_hours: String,
    pub created_ms: u64,
}

impl TeamChampion {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "person_id": self.person_id,
            "name": self.name,
            "role": self.department,
            "department": self.department,
            "focus_area": self.focus_area,
            "impact_note": self.impact_note,
            "office_hours": self.office_hours,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let name = v["name"].as_str()?.trim().to_string();
        if id.is_empty() || name.is_empty() {
            return None;
        }
        Some(Self {
            id,
            person_id: v["person_id"].as_str().unwrap_or("").to_string(),
            name,
            department: v["department"]
                .as_str()
                .or_else(|| v["role"].as_str())
                .unwrap_or("General")
                .to_string(),
            focus_area: v["focus_area"].as_str().unwrap_or("").to_string(),
            impact_note: v["impact_note"].as_str().unwrap_or("").to_string(),
            office_hours: v["office_hours"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_champ_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = CHAMP_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn load_champions_unlocked(root_data_dir: &Path) -> Vec<TeamChampion> {
    let Ok(raw) = std::fs::read_to_string(champions_path(root_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["champions"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(TeamChampion::from_json).collect())
        .unwrap_or_default()
}

fn save_champions_unlocked(root_data_dir: &Path, list: &[TeamChampion]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "champions": list.iter().map(TeamChampion::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize champions.json: {e}"))?;
    atomic_write_bytes_with_mode(&champions_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write champions.json: {e}"))
}

fn clean_field(field: &str, raw: &str, max_len: usize) -> Result<String, String> {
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

pub fn list_champions(root_data_dir: &Path) -> Vec<TeamChampion> {
    with_champ_lock(|| load_champions_unlocked(root_data_dir))
}

pub fn upsert_champion(root_data_dir: &Path, payload: &Value) -> Result<TeamChampion, String> {
    let name = clean_field("name", payload["name"].as_str().unwrap_or(""), 80)?;
    let person_id = payload["person_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| crate::slugify(&name));
    let department = clean_field(
        "department",
        payload["department"]
            .as_str()
            .or_else(|| payload["role"].as_str())
            .unwrap_or("Operations"),
        80,
    )?;
    let focus_area = clean_field(
        "focus_area",
        payload["focus_area"]
            .as_str()
            .unwrap_or("Workflow coaching & playbooks"),
        180,
    )?;
    let impact_note = payload["impact_note"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_field("impact_note", s, 240))
        .transpose()?
        .unwrap_or_default();
    let office_hours = payload["office_hours"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| clean_field("office_hours", s, 100))
        .transpose()?
        .unwrap_or_else(|| "Thu 14:00-15:00".to_string());

    let now_ms = now_millis();
    with_champ_lock(|| {
        let mut list = load_champions_unlocked(root_data_dir);
        if let Some(existing) = list.iter_mut().find(|c| {
            c.person_id.eq_ignore_ascii_case(&person_id) || c.name.eq_ignore_ascii_case(&name)
        }) {
            existing.department = department;
            existing.focus_area = focus_area;
            existing.impact_note = impact_note;
            existing.office_hours = office_hours;
            let updated = existing.clone();
            save_champions_unlocked(root_data_dir, &list)?;
            return Ok(updated);
        }
        let seq = CHAMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let champ = TeamChampion {
            id: format!("champ-{now_ms}-{seq}"),
            person_id,
            name,
            department,
            focus_area,
            impact_note,
            office_hours,
            created_ms: now_ms,
        };
        list.push(champ.clone());
        save_champions_unlocked(root_data_dir, &list)?;
        Ok(champ)
    })
}

pub fn compute_readiness_scorecard(root_data_dir: &Path, people: &[crate::Person]) -> Value {
    let mut person_dirs = Vec::new();
    if people.is_empty() {
        person_dirs.push(root_data_dir.to_path_buf());
    } else {
        for p in people {
            let p_dir = root_data_dir.join("people").join(&p.id);
            if p_dir.exists() {
                person_dirs.push(p_dir);
            } else if p.id == "default" {
                person_dirs.push(root_data_dir.to_path_buf());
            }
        }
        if person_dirs.is_empty() {
            person_dirs.push(root_data_dir.to_path_buf());
        }
    }

    let total_people = person_dirs.len().max(1);
    let mut synthesized_count = 0usize;
    let mut quality_bars_count = 0usize;
    let mut goals_count = 0usize;
    let mut audits_count = 0usize;
    let mut routines_count = 0usize;
    let mut heal_events_count = 0usize;

    for dir in &person_dirs {
        if crate::context_synthesis::context_dir(dir)
            .join("brief.md")
            .exists()
        {
            synthesized_count += 1;
        }
        quality_bars_count += crate::quality_bar::load_quality_bars(dir).len();
        goals_count += crate::goal_loops::list_goals(dir).len();
        audits_count += crate::delegation_audit::list_audits(dir).len();
        routines_count += crate::routines::list_routines(dir).len();
        heal_events_count += crate::self_heal::load_heal_events(dir).len();
    }

    let precedents_count = crate::decision_log::list_precedents(root_data_dir).len();
    let evals_count = crate::private_evals::list_evals(root_data_dir).len();
    let breakthroughs = crate::playbooks::load_breakthroughs(root_data_dir);
    let team_agents = crate::team_agents::list_team_agents(root_data_dir, "admin", true);
    let (signal_rules, _) = crate::signal_triggers::list_rules_and_events(root_data_dir);
    let champions = list_champions(root_data_dir);
    let routing_policy_configured =
        crate::model_router::routing_policy_path(root_data_dir).exists();

    let context_readiness = (((synthesized_count * 70) / total_people)
        + (precedents_count.min(3) * 10))
        .min(100) as u32;
    let verification_contracts =
        ((quality_bars_count.min(4) * 15) + (evals_count.min(2) * 20)).min(100) as u32;
    let skill_coverage = ((breakthroughs.len().min(4) * 15)
        + (audits_count.min(2) * 10)
        + (champions.len().min(2) * 10))
        .min(100) as u32;
    // Every point is for something the company has done; an empty hub scores zero.
    let runtime_guardrails = ((team_agents.len().min(3) * 25) + (heal_events_count.min(5) * 5))
        .min(100) as u32;
    let cost_and_routing = ((if routing_policy_configured { 85 } else { 0 })
        + (if breakthroughs.is_empty() { 0 } else { 15 }))
        .min(100) as u32;
    let autonomous_loops = ((goals_count.min(3) * 20)
        + (signal_rules.len().min(2) * 15)
        + (routines_count.min(2) * 5))
        .min(100) as u32;

    let overall_score = (context_readiness
        + verification_contracts
        + skill_coverage
        + runtime_guardrails
        + cost_and_routing
        + autonomous_loops)
        / 6;

    json!({
        "ok": true,
        "overall_score": overall_score,
        "dimensions": [
            { "key": "context_readiness", "label": "Context Readiness", "score": context_readiness, "note": format!("{synthesized_count}/{total_people} synthesized, {precedents_count} precedents") },
            { "key": "verification_contracts", "label": "Verification & Evals", "score": verification_contracts, "note": format!("{quality_bars_count} quality bars, {evals_count} blind evals") },
            { "key": "skill_coverage", "label": "Shared Playbooks", "score": skill_coverage, "note": format!("{} playbooks, {} audits", breakthroughs.len(), audits_count) },
            { "key": "runtime_guardrails", "label": "Runtime Guardrails", "score": runtime_guardrails, "note": format!("{} team agents, {} recovery logs", team_agents.len(), heal_events_count) },
            { "key": "cost_and_routing", "label": "Cost & Routing", "score": cost_and_routing, "note": if routing_policy_configured { "Policy configured" } else { "Default policy" } },
            { "key": "autonomous_loops", "label": "Goal Loops & Signals", "score": autonomous_loops, "note": format!("{goals_count} goals, {} signal rules", signal_rules.len()) },
        ],
        "dimensions_map": {
            "context_readiness": context_readiness,
            "verification_contracts": verification_contracts,
            "skill_coverage": skill_coverage,
            "runtime_guardrails": runtime_guardrails,
            "cost_and_routing": cost_and_routing,
            "autonomous_loops": autonomous_loops,
        },
        "champions": champions.iter().map(TeamChampion::to_json).collect::<Vec<_>>(),
        "counts": {
            "people_synthesized": synthesized_count,
            "precedents": precedents_count,
            "evals": evals_count,
            "playbooks": breakthroughs.len(),
            "team_agents": team_agents.len(),
            "goals": goals_count,
            "signal_rules": signal_rules.len(),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_company_that_has_done_nothing_yet_scores_zero() {
        let dir = std::env::temp_dir().join(format!("ergon-readiness-empty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let card = compute_readiness_scorecard(&dir, &[]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(card["overall_score"], 0, "{}", card["dimensions"]);
    }
}
