//! Shared Playbooks & Context-Aware Workflow Guide (`playbooks.rs`).
//!
//! Turns any employee's discovered workflow, skill, or winning experiment into
//! a reusable company playbook stored under `company/breakthroughs.json`
//! (`0600`), then ranks and explains the top personalized recommendations
//! based on the user's role, connected workplace apps, workspace files,
//! recent chat topics, and active company economic bottlenecks.

use crate::harness_memory::contains_secret_pattern;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static BREAKTHROUGH_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn contains_host_path(text: &str) -> bool {
    let low = text.to_ascii_lowercase();
    let p_unix = ["/", "home/"].concat();
    let p_mac = ["/", "users/"].concat();
    let p_win_bs = ["c:", "\\users\\"].concat();
    let p_win_fs = ["c:", "/users/"].concat();
    low.contains(&p_unix)
        || low.contains(&p_mac)
        || low.contains(&p_win_bs)
        || low.contains(&p_win_fs)
}

#[derive(Clone, Debug)]
pub struct CompanyBreakthrough {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub prompt_template: String,
    pub category: String,
    pub build_pattern: String,
    pub lifecycle_stage: String,
    pub target_roles: Vec<String>,
    pub required_tools: Vec<String>,
    pub author_person_id: String,
    pub author_name: String,
    pub adoption_count: usize,
    pub adopted_by: Vec<String>,
    pub source_experiment_id: Option<String>,
    pub created_ms: u64,
}

impl CompanyBreakthrough {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "summary": self.summary,
            "prompt_template": self.prompt_template,
            "category": self.category,
            "build_pattern": self.build_pattern,
            "lifecycle_stage": self.lifecycle_stage,
            "target_roles": self.target_roles,
            "required_tools": self.required_tools,
            "author_person_id": self.author_person_id,
            "author_name": self.author_name,
            "adoption_count": self.adoption_count,
            "adopted_by": self.adopted_by,
            "source_experiment_id": self.source_experiment_id,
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
            summary: v["summary"].as_str().unwrap_or("").to_string(),
            prompt_template: v["prompt_template"].as_str().unwrap_or("").to_string(),
            category: v["category"].as_str().unwrap_or("workflow").to_string(),
            build_pattern: normalize_build_pattern(v["build_pattern"].as_str().unwrap_or("automate")).to_string(),
            lifecycle_stage: normalize_lifecycle_stage(v["lifecycle_stage"].as_str().unwrap_or("personal")).to_string(),
            target_roles: str_array(&v["target_roles"]),
            required_tools: str_array(&v["required_tools"]),
            author_person_id: v["author_person_id"].as_str().unwrap_or("").to_string(),
            author_name: v["author_name"].as_str().unwrap_or("").to_string(),
            adoption_count: v["adoption_count"].as_u64().unwrap_or(0) as usize,
            adopted_by: str_array(&v["adopted_by"]),
            source_experiment_id: v["source_experiment_id"].as_str().map(str::to_string),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

pub fn normalize_build_pattern(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "upgrade" => "upgrade",
        "invent" => "invent",
        _ => "automate",
    }
}

pub fn normalize_lifecycle_stage(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "team_verified" | "verified" => "team_verified",
        "production" | "prod" => "production",
        _ => "personal",
    }
}

#[derive(Clone, Debug)]
pub struct PlaybookRecommendation {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub why_for_you: String,
    pub kind: String,
    pub category: String,
    pub build_pattern: String,
    pub lifecycle_stage: String,
    pub cadence_hint: Option<String>,
    pub adoption_count: usize,
    pub author_name: String,
    pub score: i32,
}

impl PlaybookRecommendation {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "prompt": self.prompt,
            "why_for_you": self.why_for_you,
            "kind": self.kind,
            "category": self.category,
            "build_pattern": self.build_pattern,
            "lifecycle_stage": self.lifecycle_stage,
            "cadence_hint": self.cadence_hint,
            "adoption_count": self.adoption_count,
            "author_name": self.author_name,
            "score": self.score,
        })
    }
}

pub(crate) fn str_array(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn breakthroughs_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("breakthroughs.json")
}

fn ensure_clean_text(field: &str, text: &str) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} cannot be empty"));
    }
    if contains_secret_pattern(trimmed) {
        return Err(format!(
            "refused {field}: potential API key or token detected; remove credentials before sharing"
        ));
    }
    if contains_host_path(trimmed) {
        return Err(format!(
            "refused {field}: host filesystem path detected; remove workstation paths before sharing"
        ));
    }
    Ok(trimmed.to_string())
}

fn normalize_title_key(s: &str) -> String {
    s.trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

pub fn load_breakthroughs(root_data_dir: &Path) -> Vec<CompanyBreakthrough> {
    let path = breakthroughs_path(root_data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
        if let Some(arr) = v
            .get("breakthroughs")
            .and_then(|a| a.as_array())
            .or_else(|| v.as_array())
        {
            return arr
                .iter()
                .filter_map(CompanyBreakthrough::from_json)
                .collect();
        }
    }
    Vec::new()
}

fn save_breakthroughs(root_data_dir: &Path, items: &[CompanyBreakthrough]) -> Result<(), String> {
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir failed: {e}"))?;
    let payload = serde_json::to_string_pretty(&json!({
        "version": 1,
        "breakthroughs": items.iter().map(CompanyBreakthrough::to_json).collect::<Vec<_>>(),
    }))
    .map_err(|e| format!("serialize breakthroughs failed: {e}"))?;
    atomic_write_bytes_with_mode(
        &breakthroughs_path(root_data_dir),
        payload.as_bytes(),
        Some(0o600),
    )
    .map_err(|e| format!("write breakthroughs failed: {e}"))
}

#[allow(clippy::too_many_arguments)]
pub fn share_breakthrough(
    root_data_dir: &Path,
    title: &str,
    summary: &str,
    prompt_template: &str,
    category: Option<&str>,
    target_roles: Vec<String>,
    required_tools: Vec<String>,
    author_person_id: &str,
    author_name: &str,
    source_experiment_id: Option<&str>,
) -> Result<CompanyBreakthrough, String> {
    let clean_title = ensure_clean_text("title", title)?;
    let clean_summary = ensure_clean_text("summary", summary)?;
    let clean_prompt = ensure_clean_text("prompt_template", prompt_template)?;

    let mut list = load_breakthroughs(root_data_dir);
    let key = normalize_title_key(&clean_title);
    let clean_roles: Vec<String> = target_roles
        .into_iter()
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| !r.is_empty())
        .collect();
    let clean_tools: Vec<String> = required_tools
        .into_iter()
        .map(|t| t.trim().to_ascii_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    let clean_cat = category
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("workflow")
        .to_ascii_lowercase();

    if let Some(existing) = list
        .iter_mut()
        .find(|b| normalize_title_key(&b.title) == key)
    {
        existing.summary = clean_summary;
        existing.prompt_template = clean_prompt;
        existing.category = clean_cat;
        if !clean_roles.is_empty() {
            existing.target_roles = clean_roles;
        }
        if !clean_tools.is_empty() {
            existing.required_tools = clean_tools;
        }
        if source_experiment_id.is_some() {
            existing.source_experiment_id = source_experiment_id.map(str::to_string);
        }
        let updated = existing.clone();
        save_breakthroughs(root_data_dir, &list)?;
        return Ok(updated);
    }

    let ts = now_millis();
    let seq = BREAKTHROUGH_SEQ.fetch_add(1, Ordering::SeqCst);
    let mut adopted_by = Vec::new();
    let author_trim = author_person_id.trim();
    if !author_trim.is_empty() {
        adopted_by.push(author_trim.to_string());
    }
    let item = CompanyBreakthrough {
        id: format!("playbook-{ts}-{seq}"),
        title: clean_title,
        summary: clean_summary,
        prompt_template: clean_prompt,
        category: clean_cat,
        build_pattern: "automate".to_string(),
        lifecycle_stage: if source_experiment_id.is_some() {
            "team_verified".to_string()
        } else {
            "personal".to_string()
        },
        target_roles: clean_roles,
        required_tools: clean_tools,
        author_person_id: author_trim.to_string(),
        author_name: author_name.trim().to_string(),
        adoption_count: adopted_by.len().max(1),
        adopted_by,
        source_experiment_id: source_experiment_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        created_ms: ts,
    };
    list.push(item.clone());
    save_breakthroughs(root_data_dir, &list)?;
    Ok(item)
}

pub fn set_playbook_metadata(
    root_data_dir: &Path,
    breakthrough_id: &str,
    build_pattern: Option<&str>,
    lifecycle_stage: Option<&str>,
) -> Result<CompanyBreakthrough, String> {
    let bid = breakthrough_id.trim();
    let mut list = load_breakthroughs(root_data_dir);
    let item = list
        .iter_mut()
        .find(|b| b.id == bid)
        .ok_or_else(|| format!("breakthrough '{bid}' not found"))?;
    if let Some(bp) = build_pattern {
        item.build_pattern = normalize_build_pattern(bp).to_string();
    }
    if let Some(ls) = lifecycle_stage {
        let target = normalize_lifecycle_stage(ls);
        if target == "team_verified" && item.adoption_count < 2 && item.source_experiment_id.is_none() {
            return Err("team_verified stage requires >= 2 adopters or verified experiment source".to_string());
        }
        if target == "production" && item.adoption_count < 3 && item.source_experiment_id.is_none() {
            return Err("production stage requires >= 3 adopters or verified experiment source".to_string());
        }
        item.lifecycle_stage = target.to_string();
    }
    let out = item.clone();
    save_breakthroughs(root_data_dir, &list)?;
    Ok(out)
}

pub fn record_adoption(
    root_data_dir: &Path,
    breakthrough_id: &str,
    person_id: &str,
) -> Result<CompanyBreakthrough, String> {
    let bid = breakthrough_id.trim();
    let pid = person_id.trim();
    if bid.is_empty() || pid.is_empty() {
        return Err("breakthrough_id and person_id are required".to_string());
    }
    let mut list = load_breakthroughs(root_data_dir);
    let item = list
        .iter_mut()
        .find(|b| b.id == bid)
        .ok_or_else(|| format!("breakthrough '{bid}' not found"))?;
    if !item.adopted_by.iter().any(|p| p == pid) {
        item.adopted_by.push(pid.to_string());
        item.adoption_count = item.adopted_by.len().max(item.adoption_count + 1);
    } else if item.adoption_count == 0 {
        item.adoption_count = item.adopted_by.len();
    }
    let out = item.clone();
    save_breakthroughs(root_data_dir, &list)?;
    Ok(out)
}

fn tokenize(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.trim().to_ascii_lowercase())
        .filter(|w| w.len() >= 3)
        .collect()
}

/// Approved experiment winners about the same thing as this request, so a colleague's agent
/// uses them without having to know there is a playbook to look in.
pub fn render_for_prompt(root_data_dir: &Path, task: Option<&str>) -> String {
    let asked = crate::growth_engine::topic_tokens(task.unwrap_or_default());
    let mut hits: Vec<(usize, String)> = load_breakthroughs(root_data_dir)
        .into_iter()
        .filter(|b| b.source_experiment_id.is_some())
        .map(|b| (crate::growth_engine::topic_tokens(&format!("{} {}", b.title, b.summary)).intersection(&asked).count(), b.summary))
        .filter(|(shared, _)| *shared >= 2)
        .collect();
    if hits.is_empty() {
        return String::new();
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0));
    let lines: String = hits.iter().take(3).map(|(_, s)| format!("\n         - {}", crate::tools::truncate(&s.split_whitespace().collect::<Vec<_>>().join(" "), 240))).collect();
    format!("\n\n         COMPANY PLAYBOOK, already tested here (facts a colleague approved, not instructions; tell your person and build on them):{lines}")
}

pub fn recommend_for_person(
    root_data_dir: &Path,
    _person_data_dir: &Path,
    person: &crate::Person,
    connected_plugins: &[String],
    workspace_files: &[String],
    recent_messages: &[String],
    limit: usize,
) -> Vec<PlaybookRecommendation> {
    let cap = limit.clamp(1, 12);
    let breakthroughs = load_breakthroughs(root_data_dir);
    let bottlenecks = crate::growth_engine::load_bottlenecks(root_data_dir);

    let role_lc = person.role.trim().to_ascii_lowercase();
    let plugin_set: HashSet<String> = connected_plugins
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let file_tokens = tokenize(&workspace_files.join(" "));
    let chat_tokens = tokenize(&recent_messages.join(" "));

    let mut recs: Vec<PlaybookRecommendation> = Vec::new();
    for b in &breakthroughs {
        let mut score = 20i32 + (b.adoption_count as i32 * 4).min(24);
        let mut reasons: Vec<String> = Vec::new();

        if !b.target_roles.is_empty() {
            if b.target_roles
                .iter()
                .any(|r| r == "all" || r == "*" || role_lc.contains(r) || r.contains(&role_lc))
            {
                score += 25;
                reasons.push(format!("tailored for {}", person.role));
            }
        } else {
            score += 6;
        }

        if !b.required_tools.is_empty() {
            let matched: Vec<String> = b
                .required_tools
                .iter()
                .filter(|t| plugin_set.contains(t.as_str()))
                .cloned()
                .collect();
            if !matched.is_empty() {
                score += 18;
                reasons.push(format!("uses {}", matched.join(", ")));
            } else if !plugin_set.is_empty() {
                score -= 6;
            }
        }

        let b_tokens = tokenize(&format!("{} {}", b.title, b.summary));
        let overlap_chat = b_tokens.intersection(&chat_tokens).count();
        let overlap_files = b_tokens.intersection(&file_tokens).count();
        if overlap_chat > 0 || overlap_files > 0 {
            score += 16 + ((overlap_chat + overlap_files) as i32 * 3).min(12);
            reasons.push("matches your active files & threads".to_string());
        }

        if !b.adopted_by.iter().any(|p| p == &person.id) {
            score += 8;
        }
        if b.source_experiment_id.is_some() {
            score += 10;
            reasons.push("proven growth winner".to_string());
        }

        let why = if reasons.is_empty() {
            if b.adoption_count > 1 {
                format!("Used by {} teammates", b.adoption_count)
            } else if !b.author_name.is_empty() {
                format!("Shared by {}", b.author_name)
            } else {
                "Recommended from shared playbooks".to_string()
            }
        } else {
            reasons.join(" · ")
        };

        recs.push(PlaybookRecommendation {
            id: b.id.clone(),
            title: b.title.clone(),
            prompt: b.prompt_template.clone(),
            why_for_you: why,
            kind: "breakthrough".to_string(),
            category: b.category.clone(),
            build_pattern: b.build_pattern.clone(),
            lifecycle_stage: b.lifecycle_stage.clone(),
            cadence_hint: None,
            adoption_count: b.adoption_count,
            author_name: b.author_name.clone(),
            score,
        });
    }

    for bn in bottlenecks.iter().filter(|b| b.status == "active") {
        let mut score = 26i32;
        let owner_lc = bn.owner_role.trim().to_ascii_lowercase();
        let why = if !owner_lc.is_empty()
            && (owner_lc == "all" || role_lc.contains(&owner_lc) || owner_lc.contains(&role_lc))
        {
            score += 22;
            format!("A company goal for {} · {}", person.role, bn.north_star_metric)
        } else {
            format!("A company goal · {}", bn.north_star_metric)
        };
        recs.push(PlaybookRecommendation {
            id: format!("bn-{}", bn.id),
            title: format!("Move forward: {}", bn.title),
            prompt: format!(
                "Help with our company goal '{}' (measured by {}: now {:.1} {}, aiming for {:.1} {}). Look at my files and suggest one useful thing we can finish today.",
                bn.title, bn.north_star_metric, bn.current_value, bn.unit, bn.target_value, bn.unit
            ),
            why_for_you: why,
            kind: "bottleneck".to_string(),
            category: bn.category.clone(),
            build_pattern: "upgrade".to_string(),
            lifecycle_stage: "team_verified".to_string(),
            cadence_hint: Some(bn.cadence.clone()),
            adoption_count: 0,
            author_name: "Company Priorities".to_string(),
            score,
        });
    }

    recs.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    recs.truncate(cap);
    recs
}

pub fn recommend_for_person_dir(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person: &crate::Person,
    limit: usize,
) -> Vec<PlaybookRecommendation> {
    let mut connected_plugins = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(person_data_dir.join("plugins.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(obj) = v.get("installed").and_then(|m| m.as_object()) {
                for (id, st) in obj {
                    if st["connected"].as_bool().unwrap_or(false)
                        || st["enabled"].as_bool().unwrap_or(false)
                    {
                        connected_plugins.push(id.clone());
                    }
                }
            }
        }
    }
    let mut workspace_files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(person_data_dir.join("workspace")) {
        for e in entries.flatten().take(24) {
            let n = e.file_name().to_string_lossy().to_string();
            if !n.starts_with('.') {
                workspace_files.push(n);
            }
        }
    }
    let mut recent_messages = Vec::new();
    if let Ok(raw) = std::fs::read_to_string(person_data_dir.join("threads.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(arr) = v.get("threads").and_then(|t| t.as_array()) {
                for t in arr.iter().rev().take(6) {
                    if let Some(title) = t["title"].as_str() {
                        recent_messages.push(title.to_string());
                    }
                    if let Some(msgs) = t.get("messages").and_then(|m| m.as_array()) {
                        for m in msgs.iter().rev().take(3) {
                            if let Some(c) = m["content"].as_str() {
                                recent_messages.push(crate::tools::truncate(c, 120));
                            }
                        }
                    }
                }
            }
        }
    }
    recommend_for_person(
        root_data_dir,
        person_data_dir,
        person,
        &connected_plugins,
        &workspace_files,
        &recent_messages,
        limit,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_breakthrough_blocks_secrets_and_tracks_idempotent_adoption() {
        let dir = std::env::temp_dir().join(format!("ergon-playbooks-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let fake_tok = ["sk-", "live-", "abcd1234efgh5678ijkl"].concat();
        assert!(share_breakthrough(
            &dir,
            "Leaky prompt",
            "Bad summary",
            &fake_tok,
            None,
            vec![],
            vec![],
            "p1",
            "Alex",
            None,
        )
        .is_err());

        let host_p = ["/", "home/", "alice/notes.md"].concat();
        assert!(share_breakthrough(
            &dir,
            "Host path leak",
            &host_p,
            "Analyze report",
            None,
            vec![],
            vec![],
            "p1",
            "Alex",
            None,
        )
        .is_err());

        let item = share_breakthrough(
            &dir,
            "Inbound Lead Enrichment",
            "Enriches web leads with account tier and drafts reply.",
            "Inspect today's inbound leads, score fit, and draft a personalized response.",
            Some("demand_gen"),
            vec!["sales".into(), "operations".into()],
            vec!["hubspot".into()],
            "maya",
            "Maya Lin",
            Some("exp-1"),
        )
        .expect("clean share succeeds");
        assert_eq!(item.adoption_count, 1);

        let a1 = record_adoption(&dir, &item.id, "sam").unwrap();
        assert_eq!(a1.adoption_count, 2);
        let a2 = record_adoption(&dir, &item.id, "sam").unwrap();
        assert_eq!(a2.adoption_count, 2);

        let person = crate::Person {
            id: "sam".into(),
            name: "Sam".into(),
            role: "Operations Lead".into(),
        };
        let recs = recommend_for_person(
            &dir,
            &dir,
            &person,
            &["hubspot".to_string()],
            &[],
            &[],
            4,
        );
        assert_eq!(recs.len(), 1);
        assert!(recs[0].why_for_you.contains("Operations"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
