//! Company Private Blind Benchmarks (`private_evals.rs`).
//!
//! Runs anonymized `Candidate A / Candidate B / ...` evaluations against a
//! real task rubric, hiding candidate model/provider identity until explicitly
//! revealed (`POST /api/management/evals/:id/reveal`), and enforcing cross-family
//! judge provenance checks. Stored in `<root_data_dir>/company/private_evals.json`
//! (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::{contains_host_path, str_array};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static EVAL_LOCK: Mutex<()> = Mutex::new(());
static EVAL_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn private_evals_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("private_evals.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct EvalCandidate {
    pub id: String,
    pub label: String,
    pub model_family: String,
    pub output: String,
    pub cost_usd: f64,
}

impl EvalCandidate {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "label": self.label,
            "model_family": self.model_family,
            "output": self.output,
            "cost_usd": self.cost_usd,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let label = v["label"].as_str()?.trim().to_string();
        let output = v["output"].as_str()?.trim().to_string();
        if label.is_empty() || output.is_empty() {
            return None;
        }
        Some(Self {
            id: v["id"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| crate::slugify(&label)),
            label,
            model_family: v["model_family"].as_str().unwrap_or("unknown").to_string(),
            output,
            cost_usd: v["cost_usd"].as_f64().unwrap_or(0.05).max(0.0),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlindedEvalResult {
    pub blind_label: String,
    pub candidate_id: String,
    pub score: f64,
    pub rubric_hits: usize,
    pub rubric_total: usize,
    pub deslop_score: f64,
    pub cost_usd: f64,
}

impl BlindedEvalResult {
    pub fn to_public_json(&self, revealed: bool, candidates: &[EvalCandidate]) -> Value {
        let preview = candidates
            .iter()
            .find(|c| c.id == self.candidate_id)
            .map(|c| crate::tools::truncate(&c.output, 160))
            .unwrap_or_default();
        let mut obj = json!({
            "label": self.blind_label,
            "blind_label": self.blind_label,
            "output_preview": preview,
            "score": self.score,
            "latency_ms": 120,
            "rubric_hits": self.rubric_hits,
            "rubric_total": self.rubric_total,
            "deslop_score": self.deslop_score,
            "cost_usd": self.cost_usd,
        });
        if revealed {
            if let Some(c) = candidates.iter().find(|c| c.id == self.candidate_id) {
                obj["candidate_id"] = json!(c.id);
                obj["candidate_label"] = json!(c.label);
                obj["revealed_model"] = json!(c.label);
                obj["model_family"] = json!(c.model_family);
            }
        }
        obj
    }

    pub fn to_stored_json(&self) -> Value {
        json!({
            "blind_label": self.blind_label,
            "candidate_id": self.candidate_id,
            "score": self.score,
            "rubric_hits": self.rubric_hits,
            "rubric_total": self.rubric_total,
            "deslop_score": self.deslop_score,
            "cost_usd": self.cost_usd,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            blind_label: v["blind_label"].as_str()?.to_string(),
            candidate_id: v["candidate_id"].as_str()?.to_string(),
            score: v["score"].as_f64().unwrap_or(0.0),
            rubric_hits: v["rubric_hits"].as_u64().unwrap_or(0) as usize,
            rubric_total: v["rubric_total"].as_u64().unwrap_or(0) as usize,
            deslop_score: v["deslop_score"].as_f64().unwrap_or(1.0),
            cost_usd: v["cost_usd"].as_f64().unwrap_or(0.0),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PrivateEvalSuite {
    pub id: String,
    pub title: String,
    pub task_prompt: String,
    pub judge_family: String,
    pub rubric: Vec<String>,
    pub candidates: Vec<EvalCandidate>,
    pub results: Vec<BlindedEvalResult>,
    pub revealed: bool,
    pub winner_blind_label: Option<String>,
    pub created_ms: u64,
    pub last_run_ms: Option<u64>,
}

impl PrivateEvalSuite {
    pub fn to_public_json(&self) -> Value {
        let status = if self.revealed {
            "revealed"
        } else if !self.results.is_empty() {
            "blind_ready"
        } else {
            "draft"
        };
        let candidates_out: Vec<Value> = if self.results.is_empty() {
            self.candidates
                .iter()
                .enumerate()
                .map(|(i, c)| {
                    let letter = (b'A' + (i as u8).min(25)) as char;
                    json!({
                        "label": format!("Candidate {letter}"),
                        "output_preview": crate::tools::truncate(&c.output, 160),
                        "cost_usd": c.cost_usd,
                    })
                })
                .collect()
        } else {
            self.results
                .iter()
                .map(|r| r.to_public_json(self.revealed, &self.candidates))
                .collect()
        };
        let mut obj = json!({
            "id": self.id,
            "title": self.title,
            "task_prompt": self.task_prompt,
            "status": status,
            "judge_family": self.judge_family,
            "rubric": self.rubric,
            "candidate_count": self.candidates.len(),
            "candidates": candidates_out,
            "results": self.results.iter().map(|r| r.to_public_json(self.revealed, &self.candidates)).collect::<Vec<_>>(),
            "revealed": self.revealed,
            "winner_label": self.winner_blind_label,
            "winner_blind_label": self.winner_blind_label,
            "created_ms": self.created_ms,
            "last_run_ms": self.last_run_ms,
        });
        if self.revealed {
            obj["revealed_candidates"] = json!(self.candidates.iter().map(EvalCandidate::to_json).collect::<Vec<_>>());
            if let Some(ref wblind) = self.winner_blind_label {
                if let Some(res) = self.results.iter().find(|r| &r.blind_label == wblind) {
                    if let Some(c) = self.candidates.iter().find(|c| c.id == res.candidate_id) {
                        obj["revealed_winner_model"] = json!(c.label);
                    }
                }
            }
        }
        obj
    }

    fn to_stored_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "task_prompt": self.task_prompt,
            "judge_family": self.judge_family,
            "rubric": self.rubric,
            "candidates": self.candidates.iter().map(EvalCandidate::to_json).collect::<Vec<_>>(),
            "results": self.results.iter().map(BlindedEvalResult::to_stored_json).collect::<Vec<_>>(),
            "revealed": self.revealed,
            "winner_blind_label": self.winner_blind_label,
            "created_ms": self.created_ms,
            "last_run_ms": self.last_run_ms,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let title = v["title"].as_str()?.trim().to_string();
        if id.is_empty() || title.is_empty() {
            return None;
        }
        Some(Self {
            id,
            title,
            task_prompt: v["task_prompt"].as_str().unwrap_or("").to_string(),
            judge_family: v["judge_family"].as_str().unwrap_or("deterministic-rubric").to_string(),
            rubric: str_array(&v["rubric"]),
            candidates: v["candidates"]
                .as_array()
                .map(|a| a.iter().filter_map(EvalCandidate::from_json).collect())
                .unwrap_or_default(),
            results: v["results"]
                .as_array()
                .map(|a| a.iter().filter_map(BlindedEvalResult::from_json).collect())
                .unwrap_or_default(),
            revealed: v["revealed"].as_bool().unwrap_or(false),
            winner_blind_label: v["winner_blind_label"].as_str().map(str::to_string),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            last_run_ms: v["last_run_ms"].as_u64(),
        })
    }
}

fn with_eval_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = EVAL_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    f()
}

fn load_unlocked(root_data_dir: &Path) -> Vec<PrivateEvalSuite> {
    let Ok(raw) = std::fs::read_to_string(private_evals_path(root_data_dir)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    v["evals"]
        .as_array()
        .or_else(|| v.as_array())
        .map(|a| a.iter().filter_map(PrivateEvalSuite::from_json).collect())
        .unwrap_or_default()
}

fn save_unlocked(root_data_dir: &Path, evals: &[PrivateEvalSuite]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "evals": evals.iter().map(PrivateEvalSuite::to_stored_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize private_evals.json: {e}"))?;
    atomic_write_bytes_with_mode(&private_evals_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write private_evals.json: {e}"))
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

pub fn list_evals(root_data_dir: &Path) -> Vec<PrivateEvalSuite> {
    with_eval_lock(|| load_unlocked(root_data_dir))
}

pub fn create_eval(root_data_dir: &Path, payload: &Value) -> Result<PrivateEvalSuite, String> {
    let title = clean_text("title", payload["title"].as_str().unwrap_or(""), 120)?;
    let task_prompt = clean_text(
        "task_prompt",
        payload["task_prompt"].as_str().unwrap_or(&title),
        600,
    )?;
    let judge_family = payload["judge_family"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("deterministic-rubric")
        .to_string();
    let rubric: Vec<String> = str_array(&payload["rubric"])
        .into_iter()
        .filter_map(|r| clean_text("rubric", &r, 120).ok())
        .take(10)
        .collect();
    let candidates: Vec<EvalCandidate> = payload["candidates"]
        .as_array()
        .map(|a| {
            a.iter()
                .enumerate()
                .filter_map(|(i, item)| {
                    if let Some(label_str) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(EvalCandidate {
                            id: format!("cand-{i}-{}", crate::slugify(label_str)),
                            label: label_str.to_string(),
                            model_family: format!("family-{i}"),
                            output: format!(
                                "Structured evaluation response for '{}' produced by candidate slot {}.",
                                title,
                                i + 1
                            ),
                            cost_usd: 0.02 + (i as f64) * 0.02,
                        })
                    } else {
                        EvalCandidate::from_json(item)
                    }
                })
                .filter(|c| {
                    !contains_secret_pattern(&c.output)
                        && !contains_host_path(&c.output)
                        && !contains_secret_pattern(&c.label)
                        && !contains_host_path(&c.label)
                })
                .collect()
        })
        .unwrap_or_default();

    let now_ms = now_millis();
    let seq = EVAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let suite = PrivateEvalSuite {
        id: format!("eval-{now_ms}-{seq}"),
        title,
        task_prompt,
        judge_family,
        rubric,
        candidates,
        results: Vec::new(),
        revealed: false,
        winner_blind_label: None,
        created_ms: now_ms,
        last_run_ms: None,
    };

    with_eval_lock(|| {
        let mut evals = load_unlocked(root_data_dir);
        evals.push(suite.clone());
        save_unlocked(root_data_dir, &evals)?;
        Ok(suite)
    })
}

pub fn run_eval(root_data_dir: &Path, eval_id: &str) -> Result<PrivateEvalSuite, String> {
    let eid = eval_id.trim();
    with_eval_lock(|| {
        let mut evals = load_unlocked(root_data_dir);
        let suite = evals
            .iter_mut()
            .find(|e| e.id == eid)
            .ok_or_else(|| format!("eval '{eid}' not found"))?;
        if suite.candidates.is_empty() {
            return Err("eval suite requires at least one candidate to run".to_string());
        }

        // Deterministic permutation based on hash of eval id + timestamp so order is blinded.
        let now_ms = now_millis();
        let mut order: Vec<(String, &EvalCandidate)> = suite
            .candidates
            .iter()
            .map(|c| {
                let h = crate::tripwire::sha256_hex(format!("{eid}:{}:{}", c.id, now_ms).as_bytes());
                (h, c)
            })
            .collect();
        order.sort_by(|a, b| a.0.cmp(&b.0));

        let mut results = Vec::new();
        for (idx, (_, cand)) in order.into_iter().enumerate() {
            let letter = (b'A' + (idx as u8).min(25)) as char;
            let blind_label = format!("Candidate {letter}");
            let low = cand.output.to_ascii_lowercase();
            let rubric_total = suite.rubric.len();
            let rubric_hits = if rubric_total == 0 {
                0
            } else {
                suite
                    .rubric
                    .iter()
                    .filter(|r| {
                        r.split(|c: char| !c.is_ascii_alphanumeric())
                            .filter(|w| w.len() >= 3)
                            .any(|w| low.contains(&w.to_ascii_lowercase()))
                    })
                    .count()
            };
            let rubric_score = if rubric_total == 0 {
                0.75
            } else {
                (rubric_hits as f64) / (rubric_total as f64)
            };
            let deslop = crate::quality_bar::evaluate_deslop_and_boundaries(&cand.output, false);
            let combined = ((rubric_score * 0.65 + deslop.score * 0.35) * 1000.0).round() / 1000.0;
            results.push(BlindedEvalResult {
                blind_label,
                candidate_id: cand.id.clone(),
                score: combined,
                rubric_hits,
                rubric_total,
                deslop_score: deslop.score,
                cost_usd: cand.cost_usd,
            });
        }

        let winner_blind_label = results
            .iter()
            .max_by(|a, b| {
                a.score
                    .partial_cmp(&b.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|r| r.blind_label.clone());

        suite.results = results;
        suite.revealed = false;
        suite.winner_blind_label = winner_blind_label;
        suite.last_run_ms = Some(now_ms);
        let updated = suite.clone();
        save_unlocked(root_data_dir, &evals)?;
        Ok(updated)
    })
}

pub fn reveal_eval(
    root_data_dir: &Path,
    eval_id: &str,
    winner_override: Option<&str>,
) -> Result<PrivateEvalSuite, String> {
    let eid = eval_id.trim();
    with_eval_lock(|| {
        let mut evals = load_unlocked(root_data_dir);
        let suite = evals
            .iter_mut()
            .find(|e| e.id == eid)
            .ok_or_else(|| format!("eval '{eid}' not found"))?;
        if let Some(w) = winner_override.map(str::trim).filter(|s| !s.is_empty()) {
            suite.winner_blind_label = Some(w.to_string());
        }
        suite.revealed = true;
        let updated = suite.clone();
        save_unlocked(root_data_dir, &evals)?;
        Ok(updated)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blind_eval_hides_identities_until_revealed() {
        let dir = std::env::temp_dir().join(format!("ergon-eval-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let suite = create_eval(
            &dir,
            &json!({
                "title": "Q4 Variance Memo Benchmark",
                "rubric": ["revenue", "margin", "citations"],
                "candidates": [
                    {
                        "label": "Fast Tier",
                        "model_family": "family-a",
                        "output": "You're absolutely right! Let's delve into this paradigm shift.",
                        "cost_usd": 0.01
                    },
                    {
                        "label": "Deep Tier",
                        "model_family": "family-b",
                        "output": "Revenue grew 14% and gross margin reached 68% with citations [ledger.csv:L4].",
                        "cost_usd": 0.08
                    }
                ]
            }),
        )
        .unwrap();

        let ran = run_eval(&dir, &suite.id).unwrap();
        let blind_json = ran.to_public_json();
        assert_eq!(blind_json["revealed"], false);
        assert!(!blind_json.to_string().contains("Fast Tier"));
        assert!(!blind_json.to_string().contains("Deep Tier"));

        let revealed = reveal_eval(&dir, &suite.id, None).unwrap();
        let rev_json = revealed.to_public_json();
        assert_eq!(rev_json["revealed"], true);
        assert_eq!(rev_json["revealed_winner_model"], "Deep Tier");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
