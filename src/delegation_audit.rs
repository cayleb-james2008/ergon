//! Workflow Delegation Audit (`delegation_audit.rs`).
//!
//! Scores candidate workflows across 5 dimensions (`0..=2` each, `0..=10` total):
//! `value_frequency`, `teachability`, `verifiability`, `reversibility`, and
//! `low_personal_taste`, classifying each into `auto_delegate`, `collaborative`,
//! or `human_led`, identifying blockers, and supporting 1-click conversion into
//! a Goal Card or scheduled Routine.

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static AUDIT_LOCK: Mutex<()> = Mutex::new(());
static AUDIT_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn delegation_audit_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("delegation_audits.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct DelegationScores {
    pub value_frequency: u8,
    pub teachability: u8,
    pub verifiability: u8,
    pub reversibility: u8,
    pub low_personal_taste: u8,
}

impl DelegationScores {
    pub fn total(&self) -> u8 {
        self.value_frequency
            + self.teachability
            + self.verifiability
            + self.reversibility
            + self.low_personal_taste
    }

    pub fn to_json(&self) -> Value {
        json!({
            "value_frequency": self.value_frequency,
            "teachability": self.teachability,
            "verifiability": self.verifiability,
            "reversibility": self.reversibility,
            "low_personal_taste": self.low_personal_taste,
            "total": self.total(),
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let clamp2 = |k: &str| v[k].as_u64().unwrap_or(1).min(2) as u8;
        Self {
            value_frequency: clamp2("value_frequency"),
            teachability: clamp2("teachability"),
            verifiability: clamp2("verifiability"),
            reversibility: clamp2("reversibility"),
            low_personal_taste: clamp2("low_personal_taste"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DelegationAuditRecord {
    pub id: String,
    pub task_name: String,
    pub description: String,
    pub scores: DelegationScores,
    pub total_score: u8,
    pub tier: String,
    pub blockers: Vec<String>,
    pub converted_kind: Option<String>,
    pub converted_id: Option<String>,
    pub created_ms: u64,
}

impl DelegationAuditRecord {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.task_name,
            "task_name": self.task_name,
            "description": self.description,
            "value_frequency": self.scores.value_frequency,
            "teachability": self.scores.teachability,
            "verifiability": self.scores.verifiability,
            "reversibility": self.scores.reversibility,
            "low_personal_taste": self.scores.low_personal_taste,
            "scores": self.scores.to_json(),
            "total_score": self.total_score,
            "tier": self.tier,
            "blockers": self.blockers,
            "converted": self.converted_id.is_some(),
            "routine_id": if self.converted_kind.as_deref() == Some("routine") { self.converted_id.clone() } else { None },
            "converted_kind": self.converted_kind,
            "converted_id": self.converted_id,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let task_name = v["task_name"]
            .as_str()
            .or_else(|| v["title"].as_str())?
            .trim()
            .to_string();
        if id.is_empty() || task_name.is_empty() {
            return None;
        }
        let scores = if v.get("scores").is_some_and(|s| s.is_object()) {
            DelegationScores::from_json(&v["scores"])
        } else {
            DelegationScores::from_json(v)
        };
        let total_score = scores.total();
        let blockers = crate::playbooks::str_array(&v["blockers"]);
        Some(Self {
            id,
            task_name,
            description: v["description"].as_str().unwrap_or("").to_string(),
            scores,
            total_score,
            tier: v["tier"]
                .as_str()
                .unwrap_or("collaborative")
                .to_string(),
            blockers,
            converted_kind: v["converted_kind"].as_str().map(str::to_string),
            converted_id: v["converted_id"].as_str().map(str::to_string),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_audit_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = AUDIT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn load_audits_unlocked(person_data_dir: &Path) -> Vec<DelegationAuditRecord> {
    let Ok(raw) = std::fs::read_to_string(delegation_audit_path(person_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["audits"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(DelegationAuditRecord::from_json)
                .collect()
        })
        .unwrap_or_default()
}

fn save_audits_unlocked(
    person_data_dir: &Path,
    audits: &[DelegationAuditRecord],
) -> Result<(), String> {
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "audits": audits.iter().map(DelegationAuditRecord::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize delegation_audits.json: {e}"))?;
    atomic_write_bytes_with_mode(&delegation_audit_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write delegation_audits.json: {e}"))
}

pub fn list_audits(person_data_dir: &Path) -> Vec<DelegationAuditRecord> {
    with_audit_lock(|| load_audits_unlocked(person_data_dir))
}

pub fn compute_tier_and_blockers(
    scores: &DelegationScores,
    explicit_blockers: &[String],
) -> (String, Vec<String>) {
    let mut blockers: Vec<String> = explicit_blockers
        .iter()
        .map(|b| b.trim().to_ascii_lowercase())
        .filter(|b| !b.is_empty())
        .collect();
    if scores.low_personal_taste == 0 && !blockers.iter().any(|b| b == "taste") {
        blockers.push("taste".to_string());
    }
    if scores.reversibility == 0 && !blockers.iter().any(|b| b == "irreversible_risk") {
        blockers.push("irreversible_risk".to_string());
    }
    if scores.verifiability == 0 && !blockers.iter().any(|b| b == "low_verifiability") {
        blockers.push("low_verifiability".to_string());
    }
    if scores.teachability == 0 && !blockers.iter().any(|b| b == "hard_to_teach") {
        blockers.push("hard_to_teach".to_string());
    }

    let total = scores.total();
    let tier = if total >= 8
        && !blockers.iter().any(|b| b == "irreversible_risk" || b == "relationship")
    {
        "auto_delegate"
    } else if total >= 4 {
        "collaborative"
    } else {
        "human_led"
    };
    (tier.to_string(), blockers)
}

pub fn create_audit(
    person_data_dir: &Path,
    payload: &Value,
) -> Result<DelegationAuditRecord, String> {
    let raw_name = payload["task_name"]
        .as_str()
        .or_else(|| payload["title"].as_str())
        .unwrap_or("")
        .trim();
    if raw_name.is_empty() {
        return Err("task_name is required".to_string());
    }
    let raw_desc = payload["description"].as_str().unwrap_or("").trim();
    if contains_secret_pattern(raw_name)
        || contains_host_path(raw_name)
        || contains_secret_pattern(raw_desc)
        || contains_host_path(raw_desc)
    {
        return Err(
            "delegation audit rejected: cannot contain secrets or local host paths".to_string(),
        );
    }

    let scores_val = if payload.get("scores").is_some_and(|v| v.is_object()) {
        &payload["scores"]
    } else {
        payload
    };
    let scores = DelegationScores::from_json(scores_val);
    let explicit_blockers = crate::playbooks::str_array(&payload["blockers"]);
    let (tier, blockers) = compute_tier_and_blockers(&scores, &explicit_blockers);

    let now_ms = now_millis();
    let seq = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    let rec = DelegationAuditRecord {
        id: format!("audit-{now_ms}-{seq}"),
        task_name: crate::tools::truncate(&crate::contracts::scrub_user_text(raw_name), 120),
        description: crate::tools::truncate(&crate::contracts::scrub_user_text(raw_desc), 400),
        total_score: scores.total(),
        scores,
        tier,
        blockers,
        converted_kind: None,
        converted_id: None,
        created_ms: now_ms,
    };

    with_audit_lock(|| {
        let mut audits = load_audits_unlocked(person_data_dir);
        audits.push(rec.clone());
        if audits.len() > 100 {
            let drop_n = audits.len() - 100;
            audits.drain(0..drop_n);
        }
        save_audits_unlocked(person_data_dir, &audits)?;
        Ok(rec)
    })
}

pub fn convert_audit(
    person_data_dir: &Path,
    audit_id: &str,
    target_kind: Option<&str>,
) -> Result<(DelegationAuditRecord, Value), String> {
    let aid = audit_id.trim();
    let rec = with_audit_lock(|| {
        load_audits_unlocked(person_data_dir)
            .into_iter()
            .find(|a| a.id == aid)
    })
    .ok_or_else(|| format!("delegation audit '{aid}' not found"))?;

    let kind = match target_kind.unwrap_or("goal").trim().to_ascii_lowercase().as_str() {
        "routine" | "schedule" => "routine",
        _ => "goal",
    };

    let (converted_id, converted_val) = if kind == "routine" {
        let prompt = if rec.description.is_empty() {
            rec.task_name.clone()
        } else {
            format!("{}: {}", rec.task_name, rec.description)
        };
        let routine = crate::routines::create_routine_with_options(
            person_data_dir,
            &rec.task_name,
            &prompt,
            "weekdays 08:30",
            None,
            None,
            true,
        )?;
        let rid = routine["id"].as_str().unwrap_or("").to_string();
        (rid, json!({ "kind": "routine", "routine": routine }))
    } else {
        let goal = crate::goal_loops::create_goal(
            person_data_dir,
            &json!({
                "title": rec.task_name,
                "objective": if rec.description.is_empty() { rec.task_name.clone() } else { rec.description.clone() },
                "output_artifact": "delegated-output.md",
                "max_cycles": 4,
                "max_cost_usd": 2.5,
            }),
        )?;
        let gid = goal.id.clone();
        (gid, json!({ "kind": "goal", "goal": goal.to_json() }))
    };

    let updated = with_audit_lock(|| {
        let mut audits = load_audits_unlocked(person_data_dir);
        let entry = audits
            .iter_mut()
            .find(|a| a.id == aid)
            .ok_or_else(|| format!("delegation audit '{aid}' not found"))?;
        entry.converted_kind = Some(kind.to_string());
        entry.converted_id = Some(converted_id);
        let cloned = entry.clone();
        save_audits_unlocked(person_data_dir, &audits)?;
        Ok::<DelegationAuditRecord, String>(cloned)
    })?;

    Ok((updated, converted_val))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegation_audit_scores_and_converts_to_goal() {
        let dir = std::env::temp_dir().join(format!("ergon-deleg-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let auto_rec = create_audit(
            &dir,
            &json!({
                "task_name": "Daily Invoice Reconciliation",
                "description": "Match settled CSV invoices against bank feed.",
                "scores": {
                    "value_frequency": 2,
                    "teachability": 2,
                    "verifiability": 2,
                    "reversibility": 2,
                    "low_personal_taste": 2
                }
            }),
        )
        .unwrap();
        assert_eq!(auto_rec.total_score, 10);
        assert_eq!(auto_rec.tier, "auto_delegate");
        assert!(auto_rec.blockers.is_empty());

        let human_rec = create_audit(
            &dir,
            &json!({
                "task_name": "Executive Severance Call",
                "scores": {
                    "value_frequency": 0,
                    "teachability": 0,
                    "verifiability": 0,
                    "reversibility": 0,
                    "low_personal_taste": 0
                },
                "blockers": ["relationship"]
            }),
        )
        .unwrap();
        assert_eq!(human_rec.tier, "human_led");
        assert!(human_rec.blockers.contains(&"taste".to_string()));
        assert!(human_rec
            .blockers
            .contains(&"irreversible_risk".to_string()));

        let (converted_rec, conv) = convert_audit(&dir, &auto_rec.id, Some("goal")).unwrap();
        assert_eq!(converted_rec.converted_kind.as_deref(), Some("goal"));
        assert_eq!(conv["kind"], "goal");
        assert_eq!(crate::goal_loops::list_goals(&dir).len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
