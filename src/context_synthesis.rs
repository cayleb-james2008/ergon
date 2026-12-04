//! Per-Employee 24-Hour Living Context Synthesis (`context_synthesis.rs`).
//!
//! Mines recent chat threads, completed work logs, workspace filenames,
//! connected plugins, and active company bottlenecks into a concise
//! `context_digest.json` (`0600`) so every new session opens already knowing
//! the employee's active projects, tools, and priorities without repeating
//! setup — while scrubbing secret patterns and host paths before persistence.

use crate::harness_memory::contains_secret_pattern;
use crate::records::now_millis;
use crate::sensei::{contains_host_path, str_array};
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DEFAULT_SYNTHESIS_MAX_AGE_MS: u64 = 86_400_000;

#[derive(Clone, Debug, Default)]
pub struct ContextDigest {
    pub version: u32,
    pub person_id: String,
    pub synthesized_at_ms: u64,
    pub next_due_ms: u64,
    pub active_projects: Vec<String>,
    pub key_collaborators: Vec<String>,
    pub connected_apps: Vec<String>,
    pub recent_outcomes: Vec<String>,
    pub open_questions: Vec<String>,
    pub stale_pruned: usize,
    pub summary_markdown: String,
}

impl ContextDigest {
    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "person_id": self.person_id,
            "synthesized_at_ms": self.synthesized_at_ms,
            "next_due_ms": self.next_due_ms,
            "active_projects": self.active_projects,
            "key_collaborators": self.key_collaborators,
            "connected_apps": self.connected_apps,
            "recent_outcomes": self.recent_outcomes,
            "open_questions": self.open_questions,
            "stale_pruned": self.stale_pruned,
            "summary_markdown": self.summary_markdown,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let person_id = v["person_id"].as_str()?.trim().to_string();
        if person_id.is_empty() {
            return None;
        }
        Some(Self {
            version: v["version"].as_u64().unwrap_or(1) as u32,
            person_id,
            synthesized_at_ms: v["synthesized_at_ms"].as_u64().unwrap_or(0),
            next_due_ms: v["next_due_ms"].as_u64().unwrap_or(0),
            active_projects: str_array(&v["active_projects"]),
            key_collaborators: str_array(&v["key_collaborators"]),
            connected_apps: str_array(&v["connected_apps"]),
            recent_outcomes: str_array(&v["recent_outcomes"]),
            open_questions: str_array(&v["open_questions"]),
            stale_pruned: v["stale_pruned"].as_u64().unwrap_or(0) as usize,
            summary_markdown: v["summary_markdown"].as_str().unwrap_or("").to_string(),
        })
    }
}

pub fn digest_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("context_digest.json")
}

fn sanitize_entry(s: &str, max_len: usize) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || contains_secret_pattern(trimmed) || contains_host_path(trimmed) {
        return None;
    }
    let clean = crate::contracts::scrub_user_text(trimmed);
    let compact: String = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.is_empty() || contains_secret_pattern(&compact) || contains_host_path(&compact) {
        return None;
    }
    Some(crate::tools::truncate(&compact, max_len))
}

pub fn load_digest(person_data_dir: &Path) -> Option<ContextDigest> {
    let raw = std::fs::read_to_string(digest_path(person_data_dir)).ok()?;
    let v = serde_json::from_str::<Value>(&raw).ok()?;
    ContextDigest::from_json(&v)
}

pub fn synthesize_person_context(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person: &crate::Person,
) -> Result<ContextDigest, String> {
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let now = now_millis();

    let mut active_projects: Vec<String> = Vec::new();
    let mut seen_proj: HashSet<String> = HashSet::new();
    let mut open_questions: Vec<String> = Vec::new();
    let mut stale_pruned = 0usize;

    if let Ok(raw) = std::fs::read_to_string(person_data_dir.join("threads.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v.get("threads").and_then(|t| t.as_array()) {
                for t in arr.iter().rev().take(12) {
                    let title = t["title"].as_str().unwrap_or("");
                    if let Some(clean) = sanitize_entry(title, 80) {
                        let key = clean.to_ascii_lowercase();
                        if key != "main teammate"
                            && !clean.is_empty()
                            && seen_proj.insert(key)
                            && active_projects.len() < 6
                        {
                            active_projects.push(clean);
                        }
                    } else if !title.trim().is_empty() {
                        stale_pruned += 1;
                    }
                    if let Some(msgs) = t.get("messages").and_then(|m| m.as_array()) {
                        for m in msgs.iter().rev().take(4) {
                            let content = m["content"].as_str().unwrap_or("");
                            if content.contains('?') && open_questions.len() < 4 {
                                if let Some(q) = sanitize_entry(content, 110) {
                                    open_questions.push(q);
                                }
                            } else if !content.is_empty() && contains_secret_pattern(content) {
                                stale_pruned += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    let mut recent_outcomes: Vec<String> = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(person_data_dir.join("work.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v
                .as_array()
                .or_else(|| v.get("items").and_then(|a| a.as_array()))
                .or_else(|| v.get("work").and_then(|a| a.as_array()))
            {
                for item in arr.iter().rev().take(6) {
                    let summary = item["summary"]
                        .as_str()
                        .or_else(|| item["title"].as_str())
                        .or_else(|| item["task"].as_str())
                        .unwrap_or("");
                    if let Some(clean) = sanitize_entry(summary, 110) {
                        if recent_outcomes.len() < 5 {
                            recent_outcomes.push(clean);
                        }
                    }
                }
            }
        }
    }

    let mut connected_apps: Vec<String> = Vec::new();
    let plugins_file = person_data_dir.join("plugins.json");
    if let Ok(raw) = std::fs::read_to_string(&plugins_file) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(obj) = v.get("installed").and_then(|m| m.as_object()) {
                for (id, st) in obj {
                    let connected = st["connected"].as_bool().unwrap_or(false)
                        || st["enabled"].as_bool().unwrap_or(false);
                    if connected {
                        if let Some(clean) = sanitize_entry(id, 40) {
                            connected_apps.push(clean);
                        }
                    }
                }
            } else if let Some(arr) = v.get("plugins").and_then(|a| a.as_array()) {
                for p in arr {
                    if p["connected"].as_bool().unwrap_or(false) {
                        if let Some(clean) =
                            p["id"].as_str().and_then(|id| sanitize_entry(id, 40))
                        {
                            connected_apps.push(clean);
                        }
                    }
                }
            }
        }
    }

    let ws_dir = person_data_dir.join("workspace");
    if let Ok(entries) = std::fs::read_dir(&ws_dir) {
        for entry in entries.flatten().take(12) {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if active_projects.len() < 8 {
                if let Some(clean) = sanitize_entry(&name, 60) {
                    if seen_proj.insert(clean.to_ascii_lowercase()) {
                        active_projects.push(clean);
                    }
                }
            }
        }
    }

    let role_lc = person.role.trim().to_ascii_lowercase();
    let mut key_collaborators: Vec<String> = Vec::new();
    for bn in crate::growth_engine::load_bottlenecks(root_data_dir)
        .into_iter()
        .filter(|b| b.status == "active")
        .take(4)
    {
        let owner_lc = bn.owner_role.trim().to_ascii_lowercase();
        if owner_lc == "all" || role_lc.contains(&owner_lc) || owner_lc.contains(&role_lc) {
            if let Some(clean) =
                sanitize_entry(&format!("Goal: {} ({})", bn.title, bn.north_star_metric), 100)
            {
                key_collaborators.push(clean);
            }
        }
    }

    let summary_markdown = if active_projects.is_empty() && recent_outcomes.is_empty() {
        format!(
            "Workspace synced for {} ({}). Ready to learn active files, apps, and goals.",
            person.name, person.role
        )
    } else {
        let mut parts = Vec::new();
        if !active_projects.is_empty() {
            parts.push(format!("Active focus: {}", active_projects.join(", ")));
        }
        if !connected_apps.is_empty() {
            parts.push(format!("Connected apps: {}", connected_apps.join(", ")));
        }
        if !recent_outcomes.is_empty() {
            parts.push(format!("Recent deliverables: {}", recent_outcomes.join("; ")));
        }
        parts.join(" | ")
    };

    let digest = ContextDigest {
        version: 1,
        person_id: person.id.clone(),
        synthesized_at_ms: now,
        next_due_ms: now.saturating_add(DEFAULT_SYNTHESIS_MAX_AGE_MS),
        active_projects,
        key_collaborators,
        connected_apps,
        recent_outcomes,
        open_questions,
        stale_pruned,
        summary_markdown,
    };
    let serialized = serde_json::to_string_pretty(&digest.to_json())
        .map_err(|e| format!("serialize context digest failed: {e}"))?;
    atomic_write_bytes_with_mode(
        &digest_path(person_data_dir),
        serialized.as_bytes(),
        Some(0o600),
    )
    .map_err(|e| format!("write context digest failed: {e}"))?;
    Ok(digest)
}

pub fn synthesize_if_stale(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person: &crate::Person,
    max_age_ms: u64,
) -> Option<ContextDigest> {
    let now = now_millis();
    if let Some(existing) = load_digest(person_data_dir) {
        if now.saturating_sub(existing.synthesized_at_ms) < max_age_ms {
            return None;
        }
    }
    synthesize_person_context(root_data_dir, person_data_dir, person).ok()
}

pub fn digest_summary_json(person_data_dir: &Path) -> Value {
    match load_digest(person_data_dir) {
        Some(d) => json!({
            "available": true,
            "synthesized_at_ms": d.synthesized_at_ms,
            "next_due_ms": d.next_due_ms,
            "active_projects": d.active_projects,
            "connected_apps": d.connected_apps,
            "recent_outcomes": d.recent_outcomes,
            "summary_markdown": d.summary_markdown,
            "stale_pruned": d.stale_pruned,
        }),
        None => json!({
            "available": false,
            "synthesized_at_ms": 0,
            "next_due_ms": 0,
            "active_projects": [],
            "connected_apps": [],
            "recent_outcomes": [],
            "summary_markdown": "",
            "stale_pruned": 0,
        }),
    }
}

pub fn render_context_digest_for_prompt(person_data_dir: &Path) -> String {
    let Some(d) = load_digest(person_data_dir) else {
        return String::new();
    };
    if d.summary_markdown.trim().is_empty() && d.active_projects.is_empty() {
        return String::new();
    }
    let mut lines = vec![
        "\n\n         LIVING 24H WORKSPACE CONTEXT (pre-synthesized so you do not ask the user to repeat recent work):".to_string(),
        format!("         - {}", d.summary_markdown),
    ];
    if !d.key_collaborators.is_empty() {
        lines.push(format!("         - {}", d.key_collaborators.join(" | ")));
    }
    let mut out = lines.join("\n");
    if out.len() > 950 {
        out.truncate(947);
        out.push_str("...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_synthesis_scrubs_secrets_and_writes_0600_digest() {
        let dir = std::env::temp_dir().join(format!("ergon-ctx-synth-{}", now_millis()));
        let p_dir = dir.join("people").join("maya");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(p_dir.join("workspace")).unwrap();

        let bad_secret = ["sk-", "ant-", "api03-TESTSECRETVALUE1234567890"].concat();
        let bad_title = ["Leaked token ", "ghp_", "1234567890abcdefghijklmnopqr"].concat();
        let threads = json!({
            "threads": [
                {
                    "id": "t1",
                    "title": "Q4 Commercial Landing Refresh",
                    "messages": [
                        { "role": "user", "content": "What should the headline conversion CTA test this week?" },
                        { "role": "assistant", "content": bad_secret }
                    ]
                },
                {
                    "id": "t2",
                    "title": bad_title,
                    "messages": []
                }
            ]
        });
        std::fs::write(p_dir.join("threads.json"), threads.to_string()).unwrap();
        std::fs::write(p_dir.join("workspace").join("pricing-matrix.csv"), "sku,price\nA,100\n")
            .unwrap();

        let person = crate::Person {
            id: "maya".into(),
            name: "Maya".into(),
            role: "Operations".into(),
        };
        let digest = synthesize_person_context(&dir, &p_dir, &person).unwrap();
        assert!(digest
            .active_projects
            .iter()
            .any(|p| p.contains("Q4 Commercial Landing Refresh")));
        assert!(digest.stale_pruned >= 1);
        assert!(!digest.summary_markdown.contains("TESTSECRETVALUE"));
        assert!(!digest.summary_markdown.contains("ghp_"));
        assert!(synthesize_if_stale(&dir, &p_dir, &person, DEFAULT_SYNTHESIS_MAX_AGE_MS).is_none());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(digest_path(&p_dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
