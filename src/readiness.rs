//! Digital Score & Team Champions (`readiness.rs`).
//!
//! Computes deterministic `0..=100` company Digital Score strictly from
//! `<root_data_dir>/company/workflows.json`: share of workflows and of minutes/week
//! that are `manual` / `assisted` / `automated`, overall + `by_role` + `by_person`,
//! and manages Team Champions in `<root_data_dir>/company/champions.json` (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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

fn with_champ_lock<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(champions_path(dir));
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
    with_champ_lock(root_data_dir, || load_champions_unlocked(root_data_dir))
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
    with_champ_lock(root_data_dir, || {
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

use crate::company_workflows::{load_workflows, CompanyWorkflow};
use std::collections::{BTreeMap, BTreeSet};

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn cadence_runs_per_week(cadence: &str) -> f64 {
    match cadence.trim().to_ascii_lowercase().as_str() {
        "day" | "daily" => 5.0,
        "week" | "weekly" => 1.0,
        "month" | "monthly" => 0.25,
        "quarter" | "quarterly" => 1.0 / 13.0,
        "year" | "yearly" | "annual" | "annually" => 1.0 / 52.0,
        _ => 0.5,
    }
}

#[derive(Clone, Default)]
struct ScoreBucket {
    manual_wfs: usize,
    assisted_wfs: usize,
    automated_wfs: usize,
    manual_mins: f64,
    assisted_mins: f64,
    automated_mins: f64,
}

impl ScoreBucket {
    fn add(&mut self, state: &str, mins_per_week: f64) {
        match state {
            "automated" => {
                self.automated_wfs += 1;
                self.automated_mins += mins_per_week;
            }
            "assisted" => {
                self.assisted_wfs += 1;
                self.assisted_mins += mins_per_week;
            }
            _ => {
                self.manual_wfs += 1;
                self.manual_mins += mins_per_week;
            }
        }
    }

    fn total_wfs(&self) -> usize {
        self.manual_wfs + self.assisted_wfs + self.automated_wfs
    }

    fn total_mins(&self) -> f64 {
        self.manual_mins + self.assisted_mins + self.automated_mins
    }

    fn score_by_workflows(&self) -> u32 {
        let tot = self.total_wfs();
        if tot == 0 {
            return 0;
        }
        let num = (self.automated_wfs as f64) * 100.0 + (self.assisted_wfs as f64) * 50.0;
        (num / tot as f64).round().clamp(0.0, 100.0) as u32
    }

    fn score_by_minutes(&self) -> u32 {
        let tot = self.total_mins();
        if tot <= 0.0 {
            return self.score_by_workflows();
        }
        let num = self.automated_mins * 100.0 + self.assisted_mins * 50.0;
        (num / tot).round().clamp(0.0, 100.0) as u32
    }

    fn to_json(&self) -> Value {
        let tot_w = self.total_wfs();
        let tot_m = self.total_mins();
        let wf_share = |n: usize| {
            if tot_w == 0 {
                0.0
            } else {
                round1((n as f64) * 100.0 / (tot_w as f64))
            }
        };
        let min_share = |m: f64| {
            if tot_m <= 0.0 {
                0.0
            } else {
                round1(m * 100.0 / tot_m)
            }
        };
        json!({
            "digital_score": self.score_by_minutes(),
            "digital_score_by_workflows": self.score_by_workflows(),
            "digital_score_by_minutes": self.score_by_minutes(),
            "workflows": {
                "total": tot_w,
                "manual": self.manual_wfs,
                "assisted": self.assisted_wfs,
                "automated": self.automated_wfs,
                "shares": {
                    "manual": wf_share(self.manual_wfs),
                    "assisted": wf_share(self.assisted_wfs),
                    "automated": wf_share(self.automated_wfs),
                }
            },
            "minutes_per_week": {
                "total": round1(tot_m),
                "manual": round1(self.manual_mins),
                "assisted": round1(self.assisted_mins),
                "automated": round1(self.automated_mins),
                "shares": {
                    "manual": min_share(self.manual_mins),
                    "assisted": min_share(self.assisted_mins),
                    "automated": min_share(self.automated_mins),
                }
            }
        })
    }
}

struct PersonInfo {
    id: String,
    name: String,
    role: String,
}

fn directory_people(root_data_dir: &Path, people: &[crate::Person]) -> Vec<PersonInfo> {
    let mut out: Vec<PersonInfo> = people
        .iter()
        .map(|p| PersonInfo {
            id: p.id.clone(),
            name: if p.name.trim().is_empty() { p.id.clone() } else { p.name.clone() },
            role: if p.role.trim().is_empty() { "member".to_string() } else { p.role.clone() },
        })
        .collect();
    let dir_path = root_data_dir.join("company").join("desk").join("directory.json");
    if let Ok(raw) = std::fs::read_to_string(dir_path) {
        if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&raw) {
            for e in arr {
                let id = e["id"].as_str().unwrap_or("").trim().to_string();
                let name = e["name"].as_str().unwrap_or("").trim().to_string();
                let role = e["role"].as_str().unwrap_or("").trim().to_string();
                if id.is_empty() && name.is_empty() {
                    continue;
                }
                if let Some(existing) = out.iter_mut().find(|p| {
                    (!id.is_empty() && p.id.eq_ignore_ascii_case(&id))
                        || (!name.is_empty() && p.name.eq_ignore_ascii_case(&name))
                }) {
                    if !role.is_empty() && matches!(existing.role.as_str(), "member" | "office" | "") {
                        existing.role = role;
                    }
                } else {
                    out.push(PersonInfo {
                        id: if id.is_empty() { crate::slugify(&name) } else { id.clone() },
                        name: if name.is_empty() { id } else { name },
                        role: if role.is_empty() { "member".to_string() } else { role },
                    });
                }
            }
        }
    }
    out
}

fn attribute_workflow<'a>(
    w: &CompanyWorkflow,
    roster: &'a [PersonInfo],
) -> (Vec<&'a PersonInfo>, Vec<String>) {
    let mut owners: Vec<String> = Vec::new();
    let mut seen_owners = BTreeSet::new();
    for s in &w.steps {
        let o = s.owner.trim();
        if !o.is_empty() && seen_owners.insert(o.to_ascii_lowercase()) {
            owners.push(o.to_string());
        }
    }
    if owners.is_empty() && !w.author_person_id.trim().is_empty() && w.author_person_id != "default" {
        owners.push(w.author_person_id.trim().to_string());
    }

    let mut matched_people: Vec<&'a PersonInfo> = Vec::new();
    let mut matched_ids = BTreeSet::new();
    let mut roles: Vec<String> = Vec::new();
    let mut seen_roles = BTreeSet::new();

    for o in &owners {
        if let Some(p) = roster.iter().find(|p| {
            p.id.eq_ignore_ascii_case(o) || p.name.eq_ignore_ascii_case(o)
        }) {
            if matched_ids.insert(p.id.clone()) {
                matched_people.push(p);
            }
            let r = p.role.trim();
            if !r.is_empty() && seen_roles.insert(r.to_ascii_lowercase()) {
                roles.push(r.to_string());
            }
        } else if seen_roles.insert(o.to_ascii_lowercase()) {
            roles.push(o.clone());
        }
    }

    if roles.is_empty() {
        if let Some(r) = w.scope.strip_prefix("role:").map(str::trim).filter(|r| !r.is_empty()) {
            roles.push(r.to_string());
        } else {
            roles.push("unassigned".to_string());
        }
    }
    (matched_people, roles)
}

/// Compute the company Digital Score strictly from `company/workflows.json`:
/// manual / assisted / automated workflow shares & minutes/week, overall + `by_role` + `by_person`.
pub fn compute_readiness_scorecard(root_data_dir: &Path, people: &[crate::Person]) -> Value {
    let workflows = load_workflows(root_data_dir);
    let roster = directory_people(root_data_dir, people);
    let champions = list_champions(root_data_dir);

    let mut overall = ScoreBucket::default();
    let mut by_role: BTreeMap<String, (String, ScoreBucket)> = BTreeMap::new();
    let mut by_person: BTreeMap<String, (&PersonInfo, ScoreBucket)> = BTreeMap::new();

    for w in &workflows {
        let mins = w
            .minutes_per_run
            .filter(|m| *m > 0.0)
            .map(|m| m * cadence_runs_per_week(&w.cadence))
            .unwrap_or(0.0);
        overall.add(&w.state, mins);

        let (matched_people, roles) = attribute_workflow(w, &roster);
        let role_share = if roles.is_empty() { 0.0 } else { mins / (roles.len() as f64) };
        for r in roles {
            let key = r.to_ascii_lowercase();
            let entry = by_role.entry(key).or_insert_with(|| (r, ScoreBucket::default()));
            entry.1.add(&w.state, role_share);
        }

        if !matched_people.is_empty() {
            let person_share = mins / (matched_people.len() as f64);
            for p in matched_people {
                let entry = by_person
                    .entry(p.id.clone())
                    .or_insert_with(|| (p, ScoreBucket::default()));
                entry.1.add(&w.state, person_share);
            }
        }
    }

    let overall_json = overall.to_json();
    let digital_score = overall_json["digital_score"].as_u64().unwrap_or(0) as u32;
    let wf_shares = &overall_json["workflows"]["shares"];
    let min_shares = &overall_json["minutes_per_week"]["shares"];
    let tot_w = overall.total_wfs();
    let tot_m = round1(overall.total_mins());

    let summary_line = if tot_w == 0 {
        "Digital score: 0% (no company workflows mapped yet)".to_string()
    } else {
        format!(
            "Digital score: {digital_score}% ({} automated, {} assisted, {} manual workflows · {tot_m} min/wk)",
            overall.automated_wfs, overall.assisted_wfs, overall.manual_wfs
        )
    };

    let by_role_json: Vec<Value> = by_role
        .into_values()
        .map(|(role_label, bucket)| {
            let mut b = bucket.to_json();
            b["role"] = json!(role_label);
            b
        })
        .collect();

    let by_person_json: Vec<Value> = by_person
        .into_values()
        .map(|(p, bucket)| {
            let mut b = bucket.to_json();
            b["person_id"] = json!(p.id);
            b["name"] = json!(p.name);
            b["role"] = json!(p.role);
            b
        })
        .collect();

    let pct_u32 = |v: &Value| v.as_f64().unwrap_or(0.0).round() as u32;
    let d_auto_wf = pct_u32(&wf_shares["automated"]);
    let d_asst_wf = pct_u32(&wf_shares["assisted"]);
    let d_man_wf = pct_u32(&wf_shares["manual"]);
    let d_auto_min = pct_u32(&min_shares["automated"]);
    let d_asst_min = pct_u32(&min_shares["assisted"]);
    let d_man_min = pct_u32(&min_shares["manual"]);

    json!({
        "ok": true,
        "overall_score": digital_score,
        "digital_score": digital_score,
        "digital_score_by_workflows": overall_json["digital_score_by_workflows"],
        "digital_score_by_minutes": overall_json["digital_score_by_minutes"],
        "summary_line": summary_line,
        "workflows": overall_json["workflows"],
        "minutes_per_week": overall_json["minutes_per_week"],
        "by_role": by_role_json,
        "by_person": by_person_json,
        "dimensions": [
            { "key": "workflows_automated", "label": "Automated workflows", "score": d_auto_wf, "note": format!("{}/{tot_w} workflows", overall.automated_wfs) },
            { "key": "workflows_assisted", "label": "Assisted workflows", "score": d_asst_wf, "note": format!("{}/{tot_w} workflows", overall.assisted_wfs) },
            { "key": "workflows_manual", "label": "Manual workflows", "score": d_man_wf, "note": format!("{}/{tot_w} workflows", overall.manual_wfs) },
            { "key": "minutes_automated", "label": "Automated time/wk", "score": d_auto_min, "note": format!("{} of {tot_m} min/wk", round1(overall.automated_mins)) },
            { "key": "minutes_assisted", "label": "Assisted time/wk", "score": d_asst_min, "note": format!("{} of {tot_m} min/wk", round1(overall.assisted_mins)) },
            { "key": "minutes_manual", "label": "Manual time/wk", "score": d_man_min, "note": format!("{} of {tot_m} min/wk", round1(overall.manual_mins)) },
        ],
        "champions": champions.iter().map(TeamChampion::to_json).collect::<Vec<_>>(),
        "counts": {
            "workflows": tot_w,
            "manual": overall.manual_wfs,
            "assisted": overall.assisted_wfs,
            "automated": overall.automated_wfs,
            "minutes_per_week": tot_m,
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
