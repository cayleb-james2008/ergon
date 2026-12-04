//! Native Harness² Experience Memory (`<root_data_dir>/company/experience_library.json`).
//!
//! Stores verified company-wide experience lessons (`0600` atomic JSON) with
//! strict secret rejection and deterministic BM25 top-K recall for both the
//! `recall_lessons` / `record_lesson` tools and automatic prompt injection.

use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use crate::slugify;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

const MAX_LESSONS: usize = 500;
static LESSON_LOCK: Mutex<()> = Mutex::new(());
static NEXT_LESSON_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn experience_library_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir
        .join("company")
        .join("experience_library.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExperienceLesson {
    pub id: String,
    pub domain: String,
    pub slug: String,
    pub cue: String,
    pub lesson: String,
    pub evidence: String,
    pub confidence: f64,
    pub verdict: String, // "helped" | "hurt" | "no_observed_effect"
    pub author_person_id: String,
    pub created_ms: u64,
}

impl ExperienceLesson {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "domain": self.domain,
            "slug": self.slug,
            "cue": self.cue,
            "lesson": self.lesson,
            "evidence": self.evidence,
            "confidence": self.confidence,
            "verdict": self.verdict,
            "author_person_id": self.author_person_id,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let cue = v["cue"].as_str().unwrap_or("").trim().to_string();
        let lesson = v["lesson"].as_str().unwrap_or("").trim().to_string();
        if id.is_empty() || cue.is_empty() || lesson.is_empty() {
            return None;
        }
        Some(Self {
            id,
            domain: v["domain"].as_str().unwrap_or("general").trim().to_string(),
            slug: v["slug"].as_str().unwrap_or("").trim().to_string(),
            cue,
            lesson,
            evidence: v["evidence"].as_str().unwrap_or("").trim().to_string(),
            confidence: v["confidence"].as_f64().unwrap_or(0.8).clamp(0.0, 1.0),
            verdict: normalize_verdict(v["verdict"].as_str().unwrap_or("helped"))
                .unwrap_or("helped")
                .to_string(),
            author_person_id: v["author_person_id"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn normalize_verdict(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "helped" => Some("helped"),
        "hurt" => Some("hurt"),
        "no_observed_effect" => Some("no_observed_effect"),
        _ => None,
    }
}

pub fn contains_secret_pattern(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let bytes = low.as_bytes();
    for (idx, _) in low.match_indices("sk-") {
        if idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric() {
            return true;
        }
    }
    const PATTERNS: &[&str] = &[
        "ergk_",
        "ergd_",
        "ergs_",
        "ghp_",
        "gho_",
        "akia",
        "aiza",
        "xoxb-",
        "xoxp-",
        "password=",
        "passwd=",
        "api_key=",
        "apikey=",
        "secret=",
        "token=",
        "bearer ",
        "-----begin ",
    ];
    PATTERNS.iter().any(|p| low.contains(p))
}

fn load_unlocked(root_data_dir: &Path) -> Vec<ExperienceLesson> {
    let path = experience_library_path(root_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["lessons"]
        .as_array()
        .map(|arr| arr.iter().filter_map(ExperienceLesson::from_json).collect())
        .unwrap_or_default()
}

fn save_unlocked(root_data_dir: &Path, items: &[ExperienceLesson]) -> Result<(), String> {
    let payload = json!({
        "lessons": items.iter().map(ExperienceLesson::to_json).collect::<Vec<_>>(),
    });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize experience_library: {e}"))?;
    atomic_write_bytes_with_mode(&experience_library_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save experience_library: {e}"))
}

pub fn record_lesson(
    root_data_dir: &Path,
    author_person_id: &str,
    args: &Value,
) -> Result<ExperienceLesson, (u16, String)> {
    let domain = args["domain"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("general");
    let cue = args["cue"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "lesson requires non-empty 'cue'".to_string()))?;
    let lesson_text = args["lesson"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| (400, "lesson requires non-empty 'lesson'".to_string()))?;
    let evidence = args["evidence"].as_str().map(str::trim).unwrap_or("");
    let raw_slug = args["slug"].as_str().map(str::trim).unwrap_or("");
    let slug = if raw_slug.is_empty() {
        slugify(cue).chars().take(48).collect::<String>()
    } else {
        slugify(raw_slug).chars().take(48).collect::<String>()
    };
    let verdict = normalize_verdict(args["verdict"].as_str().unwrap_or("helped")).ok_or_else(|| {
        (
            400,
            "verdict must be 'helped', 'hurt', or 'no_observed_effect'".to_string(),
        )
    })?;
    let confidence = args["confidence"].as_f64().unwrap_or(0.8).clamp(0.0, 1.0);

    for field in [domain, &slug, cue, lesson_text, evidence] {
        if field.contains('\0') {
            return Err((400, "lesson fields cannot contain null bytes".to_string()));
        }
        if contains_secret_pattern(field) {
            return Err((
                400,
                "rejected: experience lessons must not contain secrets, tokens, or credentials"
                    .to_string(),
            ));
        }
    }

    let now = now_millis();
    let seq = NEXT_LESSON_SEQ.fetch_add(1, Ordering::SeqCst);
    let id = format!("les-{now}-{seq}");
    let entry = ExperienceLesson {
        id,
        domain: truncate(domain, 64),
        slug,
        cue: truncate(cue, 300),
        lesson: truncate(lesson_text, 1200),
        evidence: truncate(evidence, 600),
        confidence,
        verdict: verdict.to_string(),
        author_person_id: author_person_id.to_string(),
        created_ms: now,
    };

    let _g = LESSON_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut items = load_unlocked(root_data_dir);
    // Deduplicate identical (domain, slug, cue, lesson) if re-recorded
    if let Some(existing) = items.iter_mut().find(|l| {
        l.domain.eq_ignore_ascii_case(&entry.domain)
            && l.slug == entry.slug
            && l.cue.eq_ignore_ascii_case(&entry.cue)
    }) {
        existing.lesson = entry.lesson.clone();
        existing.evidence = entry.evidence.clone();
        existing.confidence = entry.confidence;
        existing.verdict = entry.verdict.clone();
        existing.author_person_id = entry.author_person_id.clone();
        existing.created_ms = now;
        let out = existing.clone();
        save_unlocked(root_data_dir, &items).map_err(|e| (500, e))?;
        return Ok(out);
    }

    items.push(entry.clone());
    if items.len() > MAX_LESSONS {
        let drop_n = items.len() - MAX_LESSONS;
        items.drain(..drop_n);
    }
    save_unlocked(root_data_dir, &items).map_err(|e| (500, e))?;
    Ok(entry)
}

fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| w.len() >= 2)
        .filter(|w| {
            !matches!(
                w.as_str(),
                "the" | "and" | "for" | "with" | "this" | "that" | "from" | "into" | "are" | "was"
            )
        })
        .collect()
}

pub fn all_lessons(root_data_dir: &Path) -> Vec<ExperienceLesson> {
    let _g = LESSON_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    load_unlocked(root_data_dir)
}

pub fn recall_lessons(
    root_data_dir: &Path,
    query: &str,
    domain_filter: Option<&str>,
    top: usize,
) -> Vec<ExperienceLesson> {
    let _g = LESSON_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut items = load_unlocked(root_data_dir);
    let dom = domain_filter
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_lowercase());
    if let Some(ref d) = dom {
        items.retain(|l| l.domain.to_ascii_lowercase() == *d);
    }
    if items.is_empty() {
        return Vec::new();
    }

    let cap = top.clamp(1, 50);
    let q_tokens = tokenize(query);
    if q_tokens.is_empty() {
        items.sort_by(|a, b| {
            b.confidence
                .partial_cmp(&a.confidence)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.created_ms.cmp(&a.created_ms))
        });
        items.truncate(cap);
        return items;
    }

    // Deterministic BM25 ranking
    let docs: Vec<Vec<String>> = items
        .iter()
        .map(|l| tokenize(&format!("{} {} {} {} {}", l.domain, l.slug, l.cue, l.lesson, l.evidence)))
        .collect();
    let n = docs.len() as f64;
    let avgdl = (docs.iter().map(|d| d.len()).sum::<usize>() as f64 / n).max(1.0);
    let mut df: HashMap<&str, usize> = HashMap::new();
    let unique_q: HashSet<&str> = q_tokens.iter().map(String::as_str).collect();
    for term in &unique_q {
        let count = docs
            .iter()
            .filter(|doc| doc.iter().any(|w| w == term))
            .count();
        df.insert(*term, count);
    }

    let k1 = 1.5_f64;
    let b = 0.75_f64;
    let mut scored: Vec<(f64, ExperienceLesson)> = items
        .into_iter()
        .enumerate()
        .map(|(idx, lesson)| {
            let doc = &docs[idx];
            let dl = doc.len().max(1) as f64;
            let mut bm25 = 0.0_f64;
            for term in &unique_q {
                let tf = doc.iter().filter(|w| w.as_str() == *term).count() as f64;
                if tf <= 0.0 {
                    continue;
                }
                let df_t = df.get(term).copied().unwrap_or(0) as f64;
                let idf = ((n - df_t + 0.5) / (df_t + 0.5) + 1.0).ln();
                let denom = tf + k1 * (1.0 - b + b * (dl / avgdl));
                bm25 += idf * ((tf * (k1 + 1.0)) / denom);
            }
            let verdict_mult = match lesson.verdict.as_str() {
                "helped" => 1.15,
                "hurt" => 1.05,
                _ => 0.95,
            };
            let score = bm25 * verdict_mult * (0.5 + 0.5 * lesson.confidence);
            (score, lesson)
        })
        .collect();

    scored.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                b.1.confidence
                    .partial_cmp(&a.1.confidence)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| b.1.created_ms.cmp(&a.1.created_ms))
    });

    // When query has tokens, prefer items with bm25 > 0; if none match, return empty
    scored
        .into_iter()
        .filter(|(score, _)| *score > 0.0)
        .take(cap)
        .map(|(_, l)| l)
        .collect()
}

pub fn render_lessons_for_prompt(root_data_dir: &Path, task: Option<&str>) -> String {
    let q = task.unwrap_or("");
    let mut matched = recall_lessons(root_data_dir, q, None, 5);
    if matched.is_empty() && !q.trim().is_empty() {
        // Fall back to highest-confidence general lessons when no keyword matches
        matched = recall_lessons(root_data_dir, "", None, 5);
    }
    if matched.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\n         COMPANY EXPERIENCE LESSONS (top matches for this task — apply proven patterns, avoid recorded pitfalls):\n",
    );
    for l in matched {
        let ev = if l.evidence.is_empty() {
            String::new()
        } else {
            format!(" [evidence: {}]", truncate(&l.evidence, 120))
        };
        out.push_str(&format!(
            "         - [{}/{}] ({}, conf {:.2}): {} -> {}{}\n",
            l.domain, l.slug, l.verdict, l.confidence, l.cue, l.lesson, ev
        ));
    }
    out
}
