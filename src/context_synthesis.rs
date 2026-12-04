//! Per-Employee 24-Hour Living Context Synthesis (`context_synthesis.rs`).
//!
//! Mines recent chat threads, completed work logs, workspace filenames,
//! connected plugins, and active company bottlenecks into a concise
//! `context_digest.json` (`0600`) so every new session opens already knowing
//! the employee's active projects, tools, and priorities without repeating
//! setup — while scrubbing secret patterns and host paths before persistence.

use crate::harness_memory::contains_secret_pattern;
use crate::records::now_millis;
use crate::playbooks::{contains_host_path, str_array};
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

pub const DEFAULT_SYNTHESIS_MAX_AGE_MS: u64 = 86_400_000;

static CONTEXT_OVERRIDES_LOCK: Mutex<()> = Mutex::new(());

pub const CONTEXT_FILES_ORDER: &[(&str, &str)] = &[
    ("identity.md", "Identity & Role"),
    ("projects.md", "Active Projects & Deliverables"),
    ("people.md", "People & Shared Goals"),
    ("apps.md", "Connected Apps & Integrations"),
    ("taste.md", "Quality Bar & Preferences"),
    ("decisions.md", "Decision Precedents"),
    ("brief.md", "24h Living Context Brief"),
];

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

pub fn context_dir(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("context")
}

pub fn overrides_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("context_overrides.json")
}

pub fn is_valid_context_filename(name: &str) -> bool {
    CONTEXT_FILES_ORDER.iter().any(|(f, _)| *f == name)
}

pub fn title_for_context_file(name: &str) -> Option<&'static str> {
    CONTEXT_FILES_ORDER
        .iter()
        .find(|(f, _)| *f == name)
        .map(|(_, t)| *t)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinnedContextNote {
    pub section: String,
    pub note: String,
    pub created_ms: u64,
}

impl PinnedContextNote {
    pub fn to_json(&self) -> Value {
        json!({
            "section": self.section,
            "note": self.note,
            "created_ms": self.created_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let section = v["section"].as_str()?.trim().to_string();
        let note = v["note"].as_str()?.trim().to_string();
        if section.is_empty() || note.is_empty() {
            return None;
        }
        Some(Self {
            section,
            note,
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextOverrides {
    pub pinned: Vec<PinnedContextNote>,
    pub forgotten: Vec<String>,
}

impl ContextOverrides {
    pub fn to_json(&self) -> Value {
        json!({
            "worm": true,
            "pinned": self.pinned.iter().map(PinnedContextNote::to_json).collect::<Vec<_>>(),
            "forgotten": self.forgotten,
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let pinned = v["pinned"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(PinnedContextNote::from_json)
                    .collect()
            })
            .unwrap_or_default();
        let forgotten = str_array(&v["forgotten"]);
        Self { pinned, forgotten }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContextFileEntry {
    pub name: String,
    pub title: String,
    pub markdown: String,
    pub updated_ms: u64,
    pub read_only: bool,
}

impl ContextFileEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "markdown": self.markdown,
            "updated_ms": self.updated_ms,
            "read_only": self.read_only,
        })
    }
}

fn with_overrides_lock<T>(f: impl FnOnce() -> T) -> T {
    let _guard = CONTEXT_OVERRIDES_LOCK
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    f()
}

fn load_overrides_unlocked(person_data_dir: &Path) -> ContextOverrides {
    let Ok(raw) = std::fs::read_to_string(overrides_path(person_data_dir)) else {
        return ContextOverrides::default();
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return ContextOverrides::default();
    };
    ContextOverrides::from_json(&v)
}

fn save_overrides_unlocked(
    person_data_dir: &Path,
    overrides: &ContextOverrides,
) -> Result<(), String> {
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let bytes = serde_json::to_vec_pretty(&overrides.to_json())
        .map_err(|e| format!("serialize context_overrides.json: {e}"))?;
    atomic_write_bytes_with_mode(&overrides_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("write context_overrides.json: {e}"))
}

pub fn load_context_overrides(person_data_dir: &Path) -> ContextOverrides {
    with_overrides_lock(|| load_overrides_unlocked(person_data_dir))
}

pub fn normalize_context_section(raw: &str) -> Result<&'static str, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "general" | "brief" | "brief.md" => Ok("brief"),
        "identity" | "identity.md" => Ok("identity"),
        "projects" | "projects.md" => Ok("projects"),
        "people" | "people.md" => Ok("people"),
        "apps" | "apps.md" => Ok("apps"),
        "taste" | "taste.md" | "preferences" => Ok("taste"),
        "decisions" | "decisions.md" | "precedents" => Ok("decisions"),
        _ => Err(
            "section must be one of: identity, projects, people, apps, taste, decisions, brief"
                .to_string(),
        ),
    }
}

pub fn pin_context_note(
    person_data_dir: &Path,
    section: &str,
    note: &str,
) -> Result<ContextOverrides, String> {
    let raw_note = note.trim();
    if raw_note.is_empty() {
        return Err("note is required".to_string());
    }
    if contains_secret_pattern(raw_note)
        || contains_host_path(raw_note)
        || contains_secret_pattern(section)
        || contains_host_path(section)
    {
        return Err(
            "pinned context note rejected: cannot contain secrets or host paths".to_string(),
        );
    }
    let norm_section = normalize_context_section(section)?;
    let clean_note = sanitize_entry(raw_note, 280).ok_or_else(|| {
        "pinned context note rejected: empty or unsafe content".to_string()
    })?;
    let now = now_millis();

    with_overrides_lock(|| {
        let mut ov = load_overrides_unlocked(person_data_dir);
        if !ov
            .pinned
            .iter()
            .any(|p| p.section == norm_section && p.note.eq_ignore_ascii_case(&clean_note))
        {
            ov.pinned.push(PinnedContextNote {
                section: norm_section.to_string(),
                note: clean_note.clone(),
                created_ms: now,
            });
            if ov.pinned.len() > 64 {
                let drop_n = ov.pinned.len() - 64;
                ov.pinned.drain(0..drop_n);
            }
        }
        // If this exact note was previously forgotten, un-forget it when explicitly pinned.
        ov.forgotten
            .retain(|f| !f.eq_ignore_ascii_case(&clean_note));
        save_overrides_unlocked(person_data_dir, &ov)?;
        Ok(ov)
    })
}

pub fn forget_context_item(
    person_data_dir: &Path,
    item: &str,
) -> Result<ContextOverrides, String> {
    let raw_item = item.trim();
    if raw_item.is_empty() {
        return Err("item is required".to_string());
    }
    if contains_secret_pattern(raw_item) || contains_host_path(raw_item) {
        return Err(
            "forget item rejected: cannot contain secrets or host paths".to_string(),
        );
    }
    let clean_item = sanitize_entry(raw_item, 160)
        .ok_or_else(|| "forget item rejected: empty or unsafe content".to_string())?;
    let clean_lc = clean_item.to_ascii_lowercase();

    with_overrides_lock(|| {
        let mut ov = load_overrides_unlocked(person_data_dir);
        ov.pinned.retain(|p| {
            let p_lc = p.note.to_ascii_lowercase();
            !(p_lc == clean_lc || (clean_lc.len() >= 3 && p_lc.contains(&clean_lc)))
        });
        if !ov
            .forgotten
            .iter()
            .any(|f| f.eq_ignore_ascii_case(&clean_item))
        {
            ov.forgotten.push(clean_item);
            if ov.forgotten.len() > 100 {
                let drop_n = ov.forgotten.len() - 100;
                ov.forgotten.drain(0..drop_n);
            }
        }
        save_overrides_unlocked(person_data_dir, &ov)?;
        Ok(ov)
    })
}

fn is_forgotten_text(text: &str, forgotten: &[String]) -> bool {
    if forgotten.is_empty() {
        return false;
    }
    let low = text.to_ascii_lowercase();
    forgotten.iter().any(|item| {
        let needle = item.trim().to_ascii_lowercase();
        !needle.is_empty() && low.contains(&needle)
    })
}

fn scrub_markdown_line(line: &str) -> Option<String> {
    if contains_secret_pattern(line) || contains_host_path(line) {
        return None;
    }
    let scrubbed = crate::contracts::scrub_user_text(line);
    if contains_secret_pattern(&scrubbed) || contains_host_path(&scrubbed) {
        return None;
    }
    Some(scrubbed)
}

fn sanitize_markdown_doc(raw: &str) -> String {
    let mut out = Vec::new();
    for line in raw.lines() {
        if let Some(clean) = scrub_markdown_line(line) {
            out.push(clean);
        }
    }
    let mut joined = out.join("\n");
    if !joined.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn pinned_lines_for<'a>(overrides: &'a ContextOverrides, section: &str) -> Vec<&'a str> {
    overrides
        .pinned
        .iter()
        .filter(|p| p.section == section && !is_forgotten_text(&p.note, &overrides.forgotten))
        .map(|p| p.note.as_str())
        .collect()
}

fn append_pinned_section(md: &mut String, notes: &[&str]) {
    if notes.is_empty() {
        return;
    }
    md.push_str("\n## Pinned Notes\n");
    for n in notes {
        md.push_str(&format!("- {n}\n"));
    }
}

fn write_worm_context_files(
    root_data_dir: &Path,
    person_data_dir: &Path,
    person: &crate::Person,
    digest: &ContextDigest,
    overrides: &ContextOverrides,
) -> Result<(), String> {
    let dir = context_dir(person_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create context dir failed: {e}"))?;

    let policy = crate::load_workspace_policy(person_data_dir);
    let safe_name = sanitize_entry(&person.name, 80).unwrap_or_else(|| "Employee".to_string());
    let safe_role = sanitize_entry(&person.role, 80).unwrap_or_else(|| "Team Member".to_string());
    let safe_id = sanitize_entry(&person.id, 64).unwrap_or_else(|| "member".to_string());

    // 1. identity.md
    let mut identity_md = format!(
        "# Identity & Role\n\n> Read-only WORM context layer. Updated only by scheduled/explicit synthesis.\n\n- **Name:** {safe_name}\n- **Role:** {safe_role}\n- **Workspace ID:** {safe_id}\n- **Security Profile:** {}\n",
        policy.profile
    );
    append_pinned_section(&mut identity_md, &pinned_lines_for(overrides, "identity"));

    // 2. projects.md
    let mut projects_md = String::from(
        "# Active Projects & Deliverables\n\n> Read-only WORM context layer.\n\n## Active Focus\n",
    );
    if digest.active_projects.is_empty() {
        projects_md.push_str("- No active projects synthesized yet.\n");
    } else {
        for p in &digest.active_projects {
            projects_md.push_str(&format!("- {p}\n"));
        }
    }
    if !digest.recent_outcomes.is_empty() {
        projects_md.push_str("\n## Recent Deliverables\n");
        for o in &digest.recent_outcomes {
            projects_md.push_str(&format!("- {o}\n"));
        }
    }
    if !digest.open_questions.is_empty() {
        projects_md.push_str("\n## Open Questions\n");
        for q in &digest.open_questions {
            projects_md.push_str(&format!("- {q}\n"));
        }
    }
    append_pinned_section(&mut projects_md, &pinned_lines_for(overrides, "projects"));

    // 3. people.md
    let mut people_md = String::from(
        "# People & Shared Goals\n\n> Read-only WORM context layer.\n\n## Aligned Company Priorities\n",
    );
    if digest.key_collaborators.is_empty() {
        people_md.push_str("- No role-aligned priorities recorded yet.\n");
    } else {
        for c in &digest.key_collaborators {
            people_md.push_str(&format!("- {c}\n"));
        }
    }
    append_pinned_section(&mut people_md, &pinned_lines_for(overrides, "people"));

    // 4. apps.md
    let mut apps_md = String::from(
        "# Connected Apps & Integrations\n\n> Read-only WORM context layer.\n\n## Connected Workplace Apps\n",
    );
    if digest.connected_apps.is_empty() {
        apps_md.push_str("- No connected apps recorded yet.\n");
    } else {
        for a in &digest.connected_apps {
            apps_md.push_str(&format!("- {a}\n"));
        }
    }
    append_pinned_section(&mut apps_md, &pinned_lines_for(overrides, "apps"));

    // 5. taste.md
    let mut taste_md = String::from(
        "# Quality Bar & Preferences\n\n> Read-only WORM context layer.\n\n## Output Standards\n- Direct, evidence-backed writing with concrete `[file:L#]` citations or measured metrics.\n- Zero AI filler, zero ungrounded hype, and strict separation between personal notes and shared team outputs.\n",
    );
    let bars = crate::quality_bar::load_quality_bars(person_data_dir);
    let accepted_bars: Vec<_> = bars
        .iter()
        .filter(|b| !is_forgotten_text(&b.label, &overrides.forgotten))
        .take(6)
        .collect();
    if !accepted_bars.is_empty() {
        taste_md.push_str("\n## Learned Quality Bars\n");
        for b in accepted_bars {
            if let Some(clean_label) = sanitize_entry(&b.label, 80) {
                taste_md.push_str(&format!("- **{}** (`{}`)\n", clean_label, b.status));
                if let Some(recipe) = b.accepted_recipe.as_deref().and_then(|r| sanitize_entry(r, 140)) {
                    taste_md.push_str(&format!("  - Accepted recipe: {recipe}\n"));
                }
            }
        }
    }
    append_pinned_section(&mut taste_md, &pinned_lines_for(overrides, "taste"));

    // 6. decisions.md
    let precedents: Vec<_> = crate::decision_log::list_precedents(root_data_dir)
        .into_iter()
        .rev()
        .filter(|p| !is_forgotten_text(&p.title, &overrides.forgotten))
        .take(10)
        .collect();
    let mut decisions_md = String::from(
        "# Decision Precedents\n\n> Read-only WORM context layer.\n\n## Recorded Precedents\n",
    );
    if precedents.is_empty() {
        decisions_md.push_str("- No decision precedents recorded yet.\n");
    } else {
        for p in &precedents {
            if let (Some(t), Some(r)) = (
                sanitize_entry(&p.title, 100),
                sanitize_entry(&p.rationale, 180),
            ) {
                decisions_md.push_str(&format!("- **{t}** (`{}`): {r}\n", p.scope));
            }
        }
    }
    append_pinned_section(&mut decisions_md, &pinned_lines_for(overrides, "decisions"));

    // 7. brief.md
    let mut brief_md = format!(
        "# 24h Living Context Brief\n\n> Read-only WORM context layer. Synthesized at `{}` ms; next scheduled refresh at `{}` ms.\n\n## Summary\n{}\n",
        digest.synthesized_at_ms, digest.next_due_ms, digest.summary_markdown
    );
    if !precedents.is_empty() {
        brief_md.push_str("\n## Recent Decision Precedents\n");
        for p in precedents.iter().take(4) {
            if let Some(t) = sanitize_entry(&p.title, 100) {
                brief_md.push_str(&format!("- {t} (`{}`)\n", p.scope));
            }
        }
    }
    if digest.stale_pruned > 0 {
        brief_md.push_str(&format!(
            "\n- Filtered `{}` unsafe or secret-bearing items during synthesis.\n",
            digest.stale_pruned
        ));
    }
    if !overrides.forgotten.is_empty() {
        brief_md.push_str(&format!(
            "- Suppressed `{}` user-forgotten context topics.\n",
            overrides.forgotten.len()
        ));
    }
    append_pinned_section(&mut brief_md, &pinned_lines_for(overrides, "brief"));

    let files = [
        ("identity.md", identity_md),
        ("projects.md", projects_md),
        ("people.md", people_md),
        ("apps.md", apps_md),
        ("taste.md", taste_md),
        ("decisions.md", decisions_md),
        ("brief.md", brief_md),
    ];
    for (filename, content) in files {
        let scrubbed = sanitize_markdown_doc(&content);
        atomic_write_bytes_with_mode(&dir.join(filename), scrubbed.as_bytes(), Some(0o600))
            .map_err(|e| format!("write context/{filename} failed: {e}"))?;
    }
    Ok(())
}

pub fn list_context_files(person_data_dir: &Path) -> Vec<ContextFileEntry> {
    let dir = context_dir(person_data_dir);
    let fallback_ts = load_digest(person_data_dir)
        .map(|d| d.synthesized_at_ms)
        .unwrap_or(0);
    let mut out = Vec::new();
    for (name, title) in CONTEXT_FILES_ORDER {
        let path = dir.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let updated_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(fallback_ts);
        out.push(ContextFileEntry {
            name: (*name).to_string(),
            title: (*title).to_string(),
            markdown: sanitize_markdown_doc(&raw),
            updated_ms,
            read_only: true,
        });
    }
    out
}

pub fn read_context_file(person_data_dir: &Path, name: &str) -> Result<ContextFileEntry, String> {
    if !is_valid_context_filename(name) {
        return Err(format!("invalid context file '{name}'"));
    }
    let path = context_dir(person_data_dir).join(name);
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|_| format!("context file '{name}' not found"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("invalid context file '{name}'"));
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("read context/{name} failed: {e}"))?;
    let updated_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    Ok(ContextFileEntry {
        name: name.to_string(),
        title: title_for_context_file(name)
            .unwrap_or(name)
            .to_string(),
        markdown: sanitize_markdown_doc(&raw),
        updated_ms,
        read_only: true,
    })
}

pub fn context_files_payload(person_data_dir: &Path) -> Value {
    let digest = load_digest(person_data_dir);
    let overrides = load_context_overrides(person_data_dir);
    let files: Vec<Value> = list_context_files(person_data_dir)
        .into_iter()
        .map(|f| f.to_json())
        .collect();
    json!({
        "ok": true,
        "worm": true,
        "synthesized_at_ms": digest.as_ref().map(|d| d.synthesized_at_ms).unwrap_or(0),
        "next_due_ms": digest.as_ref().map(|d| d.next_due_ms).unwrap_or(0),
        "files": files,
        "pinned": overrides.pinned.iter().map(PinnedContextNote::to_json).collect::<Vec<_>>(),
        "forgotten": overrides.forgotten,
    })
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

    let overrides = load_context_overrides(person_data_dir);
    let mut filter_forgotten = |items: Vec<String>| -> Vec<String> {
        let mut kept = Vec::with_capacity(items.len());
        for item in items {
            if is_forgotten_text(&item, &overrides.forgotten) {
                stale_pruned += 1;
            } else {
                kept.push(item);
            }
        }
        kept
    };
    let active_projects = filter_forgotten(active_projects);
    let key_collaborators = filter_forgotten(key_collaborators);
    let connected_apps = filter_forgotten(connected_apps);
    let recent_outcomes = filter_forgotten(recent_outcomes);
    let open_questions = filter_forgotten(open_questions);
    let active_pins: Vec<String> = overrides
        .pinned
        .iter()
        .filter(|p| !is_forgotten_text(&p.note, &overrides.forgotten))
        .filter_map(|p| sanitize_entry(&p.note, 120))
        .collect();

    let summary_markdown = if active_projects.is_empty()
        && recent_outcomes.is_empty()
        && active_pins.is_empty()
    {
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
        if !active_pins.is_empty() {
            parts.push(format!("Pinned preferences: {}", active_pins.join("; ")));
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
    write_worm_context_files(root_data_dir, person_data_dir, person, &digest, &overrides)?;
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

    #[test]
    fn worm_markdown_portfolio_and_pin_forget_overrides() {
        let dir = std::env::temp_dir().join(format!("ergon-ctx-worm-{}", now_millis()));
        let p_dir = dir.join("people").join("alex");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(p_dir.join("workspace")).unwrap();

        let threads = json!({
            "threads": [
                {
                    "id": "t1",
                    "title": "Vendor Audit Q4",
                    "messages": []
                },
                {
                    "id": "t2",
                    "title": "Legacy CSV Cleanup",
                    "messages": []
                }
            ]
        });
        std::fs::write(p_dir.join("threads.json"), threads.to_string()).unwrap();

        let person = crate::Person {
            id: "alex".into(),
            name: "Alex".into(),
            role: "Finance".into(),
        };

        // Pin must reject secrets & host paths.
        let bad_sec = ["use ", "sk-", "1234567890abcdef"].concat();
        assert!(pin_context_note(&p_dir, "taste", &bad_sec).is_err());
        let bad_path = ["/home", "/alice/.ssh/id_rsa"].concat();
        assert!(pin_context_note(&p_dir, "projects", &bad_path).is_err());
        assert!(pin_context_note(&p_dir, "unknown_section", "hello").is_err());

        // Valid pin & forget overrides.
        let ov1 = pin_context_note(&p_dir, "taste", "Always include Variance % column").unwrap();
        assert_eq!(ov1.pinned.len(), 1);
        let ov2 = forget_context_item(&p_dir, "Legacy CSV Cleanup").unwrap();
        assert_eq!(ov2.forgotten, vec!["Legacy CSV Cleanup".to_string()]);

        let digest = synthesize_person_context(&dir, &p_dir, &person).unwrap();
        assert!(digest.active_projects.iter().any(|p| p == "Vendor Audit Q4"));
        assert!(!digest
            .active_projects
            .iter()
            .any(|p| p.contains("Legacy CSV Cleanup")));

        let files = list_context_files(&p_dir);
        assert_eq!(files.len(), 7);
        let taste = read_context_file(&p_dir, "taste.md").unwrap();
        assert!(taste.markdown.contains("Always include Variance % column"));
        assert!(taste.read_only);
        assert!(read_context_file(&p_dir, "../threads.json").is_err());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for (name, _) in CONTEXT_FILES_ORDER {
                let mode = std::fs::metadata(context_dir(&p_dir).join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600);
            }
            let ov_mode = std::fs::metadata(overrides_path(&p_dir))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(ov_mode, 0o600);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
