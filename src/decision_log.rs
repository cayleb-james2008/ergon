//! Decision Precedents Log (`decision_log.rs`).
//!
//! Stores structured organizational/workspace decision precedents in
//! `<root_data_dir>/company/decision_precedents.json` (`0600`), scrubbed of
//! secrets and host paths, and exposes keyword matching so context synthesis
//! folds relevant precedents into `context/decisions.md` and `context/brief.md`.

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::{contains_host_path, str_array};
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static DECISION_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn precedents_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("decision_precedents.json")
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecisionPrecedent {
    pub id: String,
    pub title: String,
    pub rationale: String,
    pub scope: String,
    pub tags: Vec<String>,
    pub author_id: String,
    pub author_name: String,
    pub created_ms: u64,
}

impl DecisionPrecedent {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "rationale": self.rationale,
            "scope": self.scope,
            "category": self.tags.first().cloned().unwrap_or_else(|| "policy".to_string()),
            "tags": self.tags,
            "author_id": self.author_id,
            "author_name": self.author_name,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let title = v["title"].as_str()?.trim().to_string();
        if id.is_empty() || title.is_empty() {
            return None;
        }
        Some(Self {
            id,
            title,
            rationale: v["rationale"].as_str().unwrap_or("").to_string(),
            scope: v["scope"].as_str().unwrap_or("company").to_string(),
            tags: str_array(&v["tags"]),
            author_id: v["author_id"].as_str().unwrap_or("").to_string(),
            author_name: v["author_name"].as_str().unwrap_or("").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn with_decision_lock<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(precedents_path(dir));
    f()
}

fn load_unlocked(root_data_dir: &Path) -> Vec<DecisionPrecedent> {
    // A missing file is a fresh store. An existing file that cannot be
    // read or parsed is corrupt: move it aside so its bytes survive
    // the next save, as the records stores do. Per-entry salvage (a
    // malformed precedent inside a valid array) is unchanged.
    let path = precedents_path(root_data_dir);
    let aside = |p: &Path| {
        if crate::backup_corrupt(p).is_none() {
            crate::logging::warn(
                "ergon::store",
                &format!("ergon: {} was corrupt but could not be backed up aside", p.display()),
            );
        }
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            crate::logging::warn(
                "ergon::store",
                &format!("ergon: {} could not be read: {e}", path.display()),
            );
            aside(&path);
            return Vec::new();
        }
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        aside(&path);
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        aside(&path);
        return Vec::new();
    };
    match v["precedents"].as_array().or_else(|| v.as_array()) {
        Some(a) => a.iter().filter_map(DecisionPrecedent::from_json).collect(),
        None => {
            aside(&path);
            Vec::new()
        }
    }
}

fn save_unlocked(root_data_dir: &Path, list: &[DecisionPrecedent]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&json!({
        "version": 1,
        "precedents": list.iter().map(DecisionPrecedent::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize decision_precedents.json: {e}"))?;
    atomic_write_bytes_with_mode(&precedents_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write decision_precedents.json: {e}"))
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

pub fn list_precedents(root_data_dir: &Path) -> Vec<DecisionPrecedent> {
    with_decision_lock(root_data_dir, || load_unlocked(root_data_dir))
}

pub fn create_precedent(
    root_data_dir: &Path,
    author: &crate::Person,
    payload: &Value,
) -> Result<DecisionPrecedent, String> {
    let title = clean_field("title", payload["title"].as_str().unwrap_or(""), 140)?;
    let rationale = clean_field(
        "rationale",
        payload["rationale"]
            .as_str()
            .or_else(|| payload["decision"].as_str())
            .unwrap_or(""),
        500,
    )?;
    let scope_raw = payload["scope"].as_str().unwrap_or("company").trim();
    let scope = if scope_raw.is_empty() {
        "company".to_string()
    } else {
        clean_field("scope", scope_raw, 64)?
    };
    let mut tags: Vec<String> = str_array(&payload["tags"])
        .into_iter()
        .filter_map(|t| clean_field("tag", &t, 40).ok())
        .take(10)
        .collect();
    if let Some(cat) = payload["category"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(clean_cat) = clean_field("category", cat, 40) {
            if !tags.iter().any(|t| t.eq_ignore_ascii_case(&clean_cat)) {
                tags.insert(0, clean_cat);
            }
        }
    }

    let now_ms = now_millis();
    let seq = DECISION_SEQ.fetch_add(1, Ordering::Relaxed);
    let rec = DecisionPrecedent {
        id: format!("dec-{now_ms}-{seq}"),
        title,
        rationale,
        scope,
        tags,
        author_id: author.id.clone(),
        author_name: author.name.clone(),
        created_ms: now_ms,
    };

    with_decision_lock(root_data_dir, || {
        let mut list = load_unlocked(root_data_dir);
        list.push(rec.clone());
        if list.len() > 200 {
            let drop_n = list.len() - 200;
            list.drain(0..drop_n);
        }
        save_unlocked(root_data_dir, &list)?;
        Ok(rec)
    })
}

fn tokens(s: &str) -> HashSet<String> {
    s.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| w.len() >= 3)
        .collect()
}

pub fn match_precedents(
    root_data_dir: &Path,
    query: &str,
    limit: usize,
) -> Vec<DecisionPrecedent> {
    let list = list_precedents(root_data_dir);
    let cap = limit.clamp(1, 25);
    let q_toks = tokens(query);
    if q_toks.is_empty() {
        return list.into_iter().rev().take(cap).collect();
    }

    let mut scored: Vec<(usize, DecisionPrecedent)> = list
        .into_iter()
        .filter_map(|p| {
            let hay = format!("{} {} {} {}", p.title, p.rationale, p.scope, p.tags.join(" "));
            let p_toks = tokens(&hay);
            let hits = q_toks.intersection(&p_toks).count();
            if hits > 0 {
                Some((hits, p))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.created_ms.cmp(&a.1.created_ms))
    });
    scored.into_iter().take(cap).map(|(_, p)| p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn unique_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "ergon-decision-log-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn corrupt_precedents_file_is_backed_aside_and_missing_one_is_not() {
        let root = unique_root("corrupt");
        let path = precedents_path(&root);
        let backup = path.with_extension("json.bak");

        // Missing file: fresh store, no backup.
        assert!(load_unlocked(&root).is_empty());
        assert!(!path.exists());
        assert!(!backup.exists());

        // Corrupt file: backed aside, loads empty.
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = b"{not json";
        std::fs::write(&path, original).unwrap();
        assert!(load_unlocked(&root).is_empty());
        assert!(!path.exists(), "corrupt precedents file should be renamed aside");
        assert_eq!(std::fs::read(&backup).unwrap(), original);

        // A later save creates a fresh file without destroying the backup.
        save_unlocked(
            &root,
            &[DecisionPrecedent {
                id: "d1".to_string(),
                title: "t".to_string(),
                rationale: String::new(),
                scope: "company".to_string(),
                tags: Vec::new(),
                author_id: String::new(),
                author_name: String::new(),
                created_ms: 1,
            }],
        )
        .unwrap();
        assert_eq!(load_unlocked(&root).len(), 1);
        assert_eq!(std::fs::read(&backup).unwrap(), original);

        let _ = std::fs::remove_dir_all(&root);
    }
}
