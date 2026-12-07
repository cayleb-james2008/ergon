//! Verifiable Goal Loops (`goal_loops.rs`).
//!
//! Structured Goal Cards distinct from recurring Schedules: each card defines
//! an objective, output artifact, quantitative `finish_criteria`, and hard
//! `max_cycles` + `max_cost_usd` budget caps so autonomous execution stops
//! cleanly once achieved or capped. Stored in `<person_data_dir>/goal_loops.json`
//! (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static GOAL_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn goals_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("goal_loops.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalFinishCriterion {
    pub metric: String,
    pub target: f64,
    pub current: f64,
    pub comparator: String,
    pub passed: bool,
}

impl GoalFinishCriterion {
    pub fn evaluate(&mut self) {
        self.passed = match self.comparator.as_str() {
            "<=" => self.current <= self.target,
            "==" => (self.current - self.target).abs() < 1e-6,
            _ => self.current >= self.target,
        };
    }

    pub fn to_json(&self) -> Value {
        json!({
            "metric": self.metric,
            "target": self.target,
            "current": self.current,
            "comparator": self.comparator,
            "passed": self.passed,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let metric = v["metric"].as_str()?.trim().to_string();
        if metric.is_empty() || contains_secret_pattern(&metric) || contains_host_path(&metric) {
            return None;
        }
        let target = v["target"].as_f64().unwrap_or(1.0);
        let current = v["current"].as_f64().unwrap_or(0.0);
        let comparator = match v["comparator"].as_str().unwrap_or(">=") {
            "<=" | "lte" => "<=".to_string(),
            "==" | "eq" => "==".to_string(),
            _ => ">=".to_string(),
        };
        let mut c = Self {
            metric,
            target,
            current,
            comparator,
            passed: false,
        };
        c.evaluate();
        if let Some(p) = v["passed"].as_bool() {
            c.passed = p;
        }
        Some(c)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalHistoryEntry {
    pub cycle: u32,
    pub ts_ms: u64,
    pub summary: String,
    pub cost_usd: f64,
    pub passed_count: usize,
    pub total_count: usize,
}

impl GoalHistoryEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "cycle": self.cycle,
            "ts_ms": self.ts_ms,
            "summary": self.summary,
            "note": self.summary,
            "cost_usd": self.cost_usd,
            "passed_count": self.passed_count,
            "total_count": self.total_count,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            cycle: v["cycle"].as_u64().unwrap_or(0) as u32,
            ts_ms: v["ts_ms"].as_u64().unwrap_or(0),
            summary: v["summary"].as_str().unwrap_or("").to_string(),
            cost_usd: v["cost_usd"].as_f64().unwrap_or(0.0),
            passed_count: v["passed_count"].as_u64().unwrap_or(0) as usize,
            total_count: v["total_count"].as_u64().unwrap_or(0) as usize,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoalCard {
    pub id: String,
    pub title: String,
    pub objective: String,
    pub output_artifact: String,
    pub finish_criteria: Vec<GoalFinishCriterion>,
    pub max_cycles: u32,
    pub max_cost_usd: f64,
    pub status: String,
    pub cycles_run: u32,
    pub cost_usd: f64,
    pub history: Vec<GoalHistoryEntry>,
    /// The chat thread where the main agent runs this goal.
    pub thread_id: String,
    /// Library helpers the team drew on, so the person's grade reaches them.
    pub helpers: Vec<String>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl GoalCard {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "objective": self.objective,
            "output_artifact": self.output_artifact,
            "finish_criteria": self.finish_criteria.iter().map(GoalFinishCriterion::to_json).collect::<Vec<_>>(),
            "max_cycles": self.max_cycles,
            "max_cost_usd": self.max_cost_usd,
            "status": self.status,
            "cycles_run": self.cycles_run,
            "cost_usd": self.cost_usd,
            "history": self.history.iter().map(GoalHistoryEntry::to_json).collect::<Vec<_>>(),
            "thread_id": self.thread_id,
            "helpers": self.helpers,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let title = v["title"].as_str()?.trim().to_string();
        if id.is_empty() || title.is_empty() {
            return None;
        }
        let finish_criteria = v["finish_criteria"]
            .as_array()
            .map(|a| a.iter().filter_map(GoalFinishCriterion::from_json).collect())
            .unwrap_or_default();
        let history = v["history"]
            .as_array()
            .map(|a| a.iter().filter_map(GoalHistoryEntry::from_json).collect())
            .unwrap_or_default();
        Some(Self {
            id,
            title,
            objective: v["objective"].as_str().unwrap_or("").to_string(),
            output_artifact: v["output_artifact"].as_str().unwrap_or("").to_string(),
            finish_criteria,
            max_cycles: v["max_cycles"].as_u64().unwrap_or(5).clamp(1, 50) as u32,
            max_cost_usd: v["max_cost_usd"].as_f64().unwrap_or(5.0).clamp(0.05, 500.0),
            status: v["status"].as_str().unwrap_or("active").to_string(),
            cycles_run: v["cycles_run"].as_u64().unwrap_or(0) as u32,
            cost_usd: v["cost_usd"].as_f64().unwrap_or(0.0),
            history,
            thread_id: v["thread_id"].as_str().unwrap_or("").to_string(),
            helpers: v["helpers"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_goal_lock<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(goals_path(dir));
    f()
}

fn load_goals_unlocked(person_data_dir: &Path) -> Vec<GoalCard> {
    let Ok(raw) = std::fs::read_to_string(goals_path(person_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["goals"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(GoalCard::from_json).collect())
        .unwrap_or_default()
}

fn save_goals_unlocked(person_data_dir: &Path, goals: &[GoalCard]) -> Result<(), String> {
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "goals": goals.iter().map(GoalCard::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize goal_loops.json: {e}"))?;
    atomic_write_bytes_with_mode(&goals_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write goal_loops.json: {e}"))
}

fn validate_clean_field(field: &str, raw: &str, max_len: usize) -> Result<String, String> {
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

pub fn list_goals(person_data_dir: &Path) -> Vec<GoalCard> {
    with_goal_lock(person_data_dir, || load_goals_unlocked(person_data_dir))
}

pub fn create_goal(person_data_dir: &Path, payload: &Value) -> Result<GoalCard, String> {
    let title = validate_clean_field("title", payload["title"].as_str().unwrap_or(""), 120)?;
    let objective = validate_clean_field(
        "objective",
        payload["objective"].as_str().unwrap_or(&title),
        400,
    )?;
    let raw_artifact = payload["output_artifact"]
        .as_str()
        .unwrap_or("deliverable.md")
        .trim();
    let output_artifact = if raw_artifact.is_empty() {
        "deliverable.md".to_string()
    } else {
        validate_clean_field("output_artifact", raw_artifact, 140)?
    };

    let mut finish_criteria: Vec<GoalFinishCriterion> = payload["finish_criteria"]
        .as_array()
        .map(|a| a.iter().filter_map(GoalFinishCriterion::from_json).collect())
        .unwrap_or_default();
    if finish_criteria.is_empty() {
        finish_criteria.push(GoalFinishCriterion {
            metric: "quality_score".to_string(),
            target: 0.85,
            current: 0.0,
            comparator: ">=".to_string(),
            passed: false,
        });
    }

    let max_cycles = payload["max_cycles"].as_u64().unwrap_or(5).clamp(1, 50) as u32;
    let max_cost_usd = payload["max_cost_usd"]
        .as_f64()
        .filter(|v| v.is_finite())
        .unwrap_or(5.0)
        .clamp(0.05, 500.0);

    let now_ms = now_millis();
    let seq = GOAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let card = GoalCard {
        id: format!("goal-{now_ms}-{seq}"),
        title,
        objective,
        output_artifact,
        finish_criteria,
        max_cycles,
        max_cost_usd: (max_cost_usd * 100.0).round() / 100.0,
        status: "active".to_string(),
        cycles_run: 0,
        cost_usd: 0.0,
        history: Vec::new(),
        thread_id: String::new(),
        helpers: Vec::new(),
        created_ms: now_ms,
        updated_ms: now_ms,
    };

    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        goals.push(card.clone());
        if goals.len() > 100 {
            let drop_n = goals.len() - 100;
            goals.drain(0..drop_n);
        }
        save_goals_unlocked(person_data_dir, &goals)?;
        Ok(card)
    })
}

pub fn tick_goal(
    person_data_dir: &Path,
    goal_id: &str,
    payload: &Value,
) -> Result<GoalCard, String> {
    let gid = goal_id.trim();
    if gid.is_empty() {
        return Err("goal id is required".to_string());
    }
    let cycle_cost = payload["cost_usd"]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.05)
        .min(100.0);
    let note = payload["summary"]
        .as_str()
        .or_else(|| payload["note"].as_str())
        .unwrap_or("Evaluated goal cycle.");
    let safe_note = validate_clean_field("summary", note, 240)?;

    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        let goal = goals
            .iter_mut()
            .find(|g| g.id == gid)
            .ok_or_else(|| format!("goal '{gid}' not found"))?;
        if goal.status != "active" {
            return Err(format!(
                "goal '{}' is '{}' and cannot tick further",
                goal.id, goal.status
            ));
        }

        if let Some(metrics) = payload
            .get("metrics")
            .or_else(|| payload.get("current_values"))
            .and_then(|v| v.as_object())
        {
            for crit in &mut goal.finish_criteria {
                if let Some(val) = metrics.get(&crit.metric).and_then(|v| v.as_f64()) {
                    crit.current = val;
                }
                crit.evaluate();
            }
        } else if let Some(arr) = payload.get("finish_criteria").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(m) = item["metric"].as_str() {
                    if let Some(val) = item["current"].as_f64() {
                        if let Some(c) = goal.finish_criteria.iter_mut().find(|c| c.metric == m) {
                            c.current = val;
                            c.evaluate();
                        }
                    }
                }
            }
        } else {
            for crit in &mut goal.finish_criteria {
                crit.evaluate();
            }
        }

        goal.cycles_run = goal.cycles_run.saturating_add(1);
        goal.cost_usd = ((goal.cost_usd + cycle_cost) * 10_000.0).round() / 10_000.0;
        goal.updated_ms = now_millis();

        let passed_count = goal.finish_criteria.iter().filter(|c| c.passed).count();
        let total_count = goal.finish_criteria.len();

        goal.history.push(GoalHistoryEntry {
            cycle: goal.cycles_run,
            ts_ms: goal.updated_ms,
            summary: safe_note,
            cost_usd: cycle_cost,
            passed_count,
            total_count,
        });
        if goal.history.len() > 50 {
            let drop_n = goal.history.len() - 50;
            goal.history.drain(0..drop_n);
        }

        if total_count > 0 && passed_count == total_count {
            goal.status = "achieved".to_string();
        } else if goal.cycles_run >= goal.max_cycles || goal.cost_usd >= goal.max_cost_usd {
            goal.status = "budget_capped".to_string();
        }

        let updated = goal.clone();
        save_goals_unlocked(person_data_dir, &goals)?;
        Ok(updated)
    })
}

/// A milestone the main agent reports: shows in the goal's progress without
/// spending a cycle. `done` finishes the goal.
pub fn note_goal(person_data_dir: &Path, goal_id: &str, note: &str, done: bool) -> Result<GoalCard, String> {
    let note = validate_clean_field("note", note, 240)?;
    set_goal_status(person_data_dir, goal_id, if done { "achieved" } else { "" }, Some(note))
}

/// Link a goal to its chat thread, or change its status; `note` adds a history line.
pub fn set_goal_status(person_data_dir: &Path, goal_id: &str, status: &str, note: Option<String>) -> Result<GoalCard, String> {
    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        let goal = goals.iter_mut().find(|g| g.id == goal_id.trim()).ok_or_else(|| format!("goal '{goal_id}' not found"))?;
        if !status.is_empty() {
            goal.status = status.to_string();
        }
        goal.updated_ms = now_millis();
        if let Some(summary) = note {
            let passed_count = goal.finish_criteria.iter().filter(|c| c.passed).count();
            goal.history.push(GoalHistoryEntry { cycle: goal.cycles_run, ts_ms: goal.updated_ms, summary, cost_usd: 0.0, passed_count, total_count: goal.finish_criteria.len() });
            if goal.history.len() > 50 {
                goal.history.remove(0);
            }
        }
        let updated = goal.clone();
        save_goals_unlocked(person_data_dir, &goals)?;
        Ok(updated)
    })
}

/// The goal running in this thread used this library helper.
pub fn note_helper(person_data_dir: &Path, thread_id: &str, helper: &str) {
    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        if let Some(g) = goals.iter_mut().find(|g| g.thread_id == thread_id && !g.helpers.iter().any(|h| h == helper)) {
            g.helpers.push(helper.to_string());
            let _ = save_goals_unlocked(person_data_dir, &goals);
        }
    });
}

/// Progress the harness sees for itself (a file written, a helper started), so milestones
/// show even when the model forgets to report them.
pub fn note_by_thread(person_data_dir: &Path, thread_id: &str, note: &str) {
    if thread_id.is_empty() {
        return;
    }
    if let Some(g) = list_goals(person_data_dir).into_iter().find(|g| g.thread_id == thread_id && g.status == "active") {
        let _ = note_goal(person_data_dir, &g.id, note, false);
    }
}

pub fn get_goal(person_data_dir: &Path, goal_id: &str) -> Option<GoalCard> {
    list_goals(person_data_dir).into_iter().find(|g| g.id == goal_id)
}

pub fn set_goal_thread(person_data_dir: &Path, goal_id: &str, thread_id: &str) -> Result<(), String> {
    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        let goal = goals.iter_mut().find(|g| g.id == goal_id.trim()).ok_or_else(|| format!("goal '{goal_id}' not found"))?;
        goal.thread_id = thread_id.to_string();
        save_goals_unlocked(person_data_dir, &goals)
    })
}

pub fn stop_goal(
    person_data_dir: &Path,
    goal_id: &str,
    reason: Option<&str>,
) -> Result<GoalCard, String> {
    let gid = goal_id.trim();
    with_goal_lock(person_data_dir, || {
        let mut goals = load_goals_unlocked(person_data_dir);
        let goal = goals
            .iter_mut()
            .find(|g| g.id == gid)
            .ok_or_else(|| format!("goal '{gid}' not found"))?;
        goal.status = "stopped".to_string();
        goal.updated_ms = now_millis();
        if let Some(r) = reason.map(str::trim).filter(|s| !s.is_empty()) {
            if let Ok(clean) = validate_clean_field("reason", r, 180) {
                let passed_count = goal.finish_criteria.iter().filter(|c| c.passed).count();
                let total_count = goal.finish_criteria.len();
                goal.history.push(GoalHistoryEntry {
                    cycle: goal.cycles_run,
                    ts_ms: goal.updated_ms,
                    summary: format!("Stopped: {clean}"),
                    cost_usd: 0.0,
                    passed_count,
                    total_count,
                });
            }
        }
        let updated = goal.clone();
        save_goals_unlocked(person_data_dir, &goals)?;
        Ok(updated)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goal_loop_achieves_or_caps_at_budget_and_persists_0600() {
        let dir = std::env::temp_dir().join(format!("ergon-goals-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let g1 = create_goal(
            &dir,
            &json!({
                "title": "Close Q4 Variance Report",
                "objective": "Verify all ledger variances <= 0",
                "output_artifact": "q4-variance.md",
                "finish_criteria": [
                    { "metric": "open_items", "target": 0.0, "current": 3.0, "comparator": "<=" }
                ],
                "max_cycles": 3,
                "max_cost_usd": 1.0
            }),
        )
        .unwrap();
        assert_eq!(g1.status, "active");

        let g1_t1 = tick_goal(
            &dir,
            &g1.id,
            &json!({ "metrics": { "open_items": 1.0 }, "cost_usd": 0.25, "summary": "Resolved 2 items" }),
        )
        .unwrap();
        assert_eq!(g1_t1.status, "active");

        let g1_t2 = tick_goal(
            &dir,
            &g1.id,
            &json!({ "metrics": { "open_items": 0.0 }, "cost_usd": 0.20, "summary": "All resolved" }),
        )
        .unwrap();
        assert_eq!(g1_t2.status, "achieved");
        assert!(tick_goal(&dir, &g1.id, &json!({})).is_err());

        // Budget cap check
        let g2 = create_goal(
            &dir,
            &json!({
                "title": "Capped Loop",
                "max_cycles": 2,
                "max_cost_usd": 0.50
            }),
        )
        .unwrap();
        let _ = tick_goal(&dir, &g2.id, &json!({ "cost_usd": 0.60 })).unwrap();
        let loaded = list_goals(&dir);
        assert_eq!(loaded[1].status, "budget_capped");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(goals_path(&dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn milestones_show_without_using_a_cycle_and_done_finishes_the_goal() {
        let dir = std::env::temp_dir().join(format!("goal-note-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let g = create_goal(&dir, &json!({"title": "Schedule", "max_cycles": 1})).unwrap();
        set_goal_thread(&dir, &g.id, "thread-1").unwrap();
        let g = note_goal(&dir, &g.id, "Crews checked", false).unwrap();
        assert_eq!((g.status.as_str(), g.cycles_run, g.thread_id.as_str()), ("active", 0, "thread-1"));
        let g = note_goal(&dir, &g.id, "Drafts written", true).unwrap();
        assert_eq!((g.status.as_str(), g.history.len()), ("achieved", 2));
        assert!(note_goal(&dir, "nope", "x", false).is_err());
    }
}
