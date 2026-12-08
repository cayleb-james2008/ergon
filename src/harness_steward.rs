//! Per-Agent Recursive Harness Steward (`<person_data_dir>/harness/`) & Self-Updating Skill.
//!
//! Maintains each employee's personal harness overlay atop the immutable company
//! baseline (`Library` + `company_db`):
//! - `<person_data_dir>/harness/overlay_skills.json`
//! - `<person_data_dir>/harness/experiences.json`
//! - `<person_data_dir>/harness/radar_cache.json`
//! - `<person_data_dir>/harness/rollback_log.json`
//! - `<person_data_dir>/harness/steward_state.json`
//!
//! Policy (Owner A4):
//! - Employees never manually tune the harness.
//! - Safe, license-verified, sandbox-tested updates auto-apply into the personal overlay
//!   with baseline dry-run and automatic live regression rollback.
//! - Shared company-wide promotions queue into `<root_data_dir>/company/library_promotions.json`
//!   (`scope: "promotion_queued"`) for manager review.

use crate::contracts::scrub_user_text;
use crate::harness_memory::contains_secret_pattern;
use crate::library::Library;
use crate::records::now_millis;
use crate::sse::RunEventBus;
use crate::tool_builder::{verify_and_test_tool, verify_and_test_tool_for, ToolTestCase};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{hindsight_memory, library, records, skills, slugify, token_economy, tripwire, Config};
use ring::hmac;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const MAX_EXPERIENCES: usize = 200;
const MAX_ROLLBACKS: usize = 100;
const MAX_RECENT_EVENTS: usize = 50;
const MAX_RADAR_BYTES: usize = 256 * 1024;
const MAX_PROMPT_OVERLAY_BYTES: usize = 900;

static NEXT_STEWARD_SEQ: AtomicU64 = AtomicU64::new(1);

/// One lock per person's harness folder.
fn with_steward_lock<T>(person_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(harness_dir(person_data_dir));
    f()
}

/// One lock for the company's list of skills waiting to join the shared library.
fn with_promo_lock<T>(root_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(library_promotions_path(root_data_dir));
    f()
}

pub fn harness_dir(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("harness")
}

pub fn overlay_skills_path(person_data_dir: &Path) -> PathBuf {
    harness_dir(person_data_dir).join("overlay_skills.json")
}

pub fn experiences_path(person_data_dir: &Path) -> PathBuf {
    harness_dir(person_data_dir).join("experiences.json")
}

pub fn radar_cache_path(person_data_dir: &Path) -> PathBuf {
    harness_dir(person_data_dir).join("radar_cache.json")
}

pub fn rollback_log_path(person_data_dir: &Path) -> PathBuf {
    harness_dir(person_data_dir).join("rollback_log.json")
}

pub fn steward_state_path(person_data_dir: &Path) -> PathBuf {
    harness_dir(person_data_dir).join("steward_state.json")
}

pub fn library_promotions_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir
        .join("company")
        .join("library_promotions.json")
}

pub fn signed_updates_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("signed_updates.json")
}

fn write_json_0600(path: &Path, payload: &Value) -> Result<(), String> {
    let bytes =
        serde_json::to_vec_pretty(payload).map_err(|e| format!("serialize {}: {e}", path.display()))?;
    atomic_write_bytes_with_mode(path, &bytes, Some(0o600))
        .map_err(|e| format!("write {}: {e}", path.display()))
}

fn read_json_file(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or(Value::Null)
}

pub fn normalize_permissive_license(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "mit" | "mit license" => Some("MIT"),
        "apache-2.0" | "apache 2.0" | "apache2" => Some("Apache-2.0"),
        "bsd-2-clause" | "bsd 2-clause" => Some("BSD-2-Clause"),
        "bsd-3-clause" | "bsd 3-clause" | "bsd" => Some("BSD-3-Clause"),
        "isc" => Some("ISC"),
        "company-internal" | "internal" => Some("company-internal"),
        _ => None,
    }
}

pub fn is_permissive_oss_license(raw: &str) -> bool {
    matches!(
        normalize_permissive_license(raw),
        Some("MIT" | "Apache-2.0" | "BSD-2-Clause" | "BSD-3-Clause" | "ISC")
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlaySkillSnapshot {
    pub version: u32,
    pub description: String,
    pub params: Vec<String>,
    pub source: String,
    pub tests: Vec<Value>,
}

impl OverlaySkillSnapshot {
    pub fn to_json(&self) -> Value {
        json!({
            "version": self.version,
            "description": self.description,
            "params": self.params,
            "source": self.source,
            "tests": self.tests,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let source = v["source"].as_str()?.to_string();
        if source.trim().is_empty() {
            return None;
        }
        Some(Self {
            version: v["version"].as_u64().unwrap_or(1) as u32,
            description: v["description"].as_str().unwrap_or("").to_string(),
            params: v["params"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            source,
            tests: v["tests"].as_array().cloned().unwrap_or_default(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlaySkill {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub description: String,
    pub version: u32,
    pub params: Vec<String>,
    pub source: String,
    pub tests: Vec<Value>,
    pub license: String,
    pub origin: String, // company_sync | oss_radar | self_evolved
    pub status: String, // active | rolled_back
    pub baseline_passed: bool,
    pub regression_failures: u32,
    pub installed_ms: u64,
    pub updated_ms: u64,
    pub previous_version: Option<Box<OverlaySkillSnapshot>>,
}

impl OverlaySkill {
    pub fn source_sha256(&self) -> String {
        tripwire::sha256_hex(self.source.as_bytes())
    }

    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "kind": self.kind,
            "description": self.description,
            "version": self.version,
            "params": self.params,
            "source": self.source,
            "tests": self.tests,
            "license": self.license,
            "origin": self.origin,
            "status": self.status,
            "baseline_passed": self.baseline_passed,
            "regression_failures": self.regression_failures,
            "installed_ms": self.installed_ms,
            "updated_ms": self.updated_ms,
            "source_sha256": self.source_sha256(),
            "previous_version": self.previous_version.as_ref().map(|p| p.to_json()),
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let source = v["source"].as_str()?.to_string();
        if id.is_empty() || source.trim().is_empty() {
            return None;
        }
        Some(Self {
            id: id.clone(),
            name: v["name"].as_str().unwrap_or(&id).to_string(),
            kind: v["kind"].as_str().unwrap_or("skill").to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            version: v["version"].as_u64().unwrap_or(1) as u32,
            params: v["params"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            source,
            tests: v["tests"].as_array().cloned().unwrap_or_default(),
            license: v["license"].as_str().unwrap_or("MIT").to_string(),
            origin: v["origin"].as_str().unwrap_or("oss_radar").to_string(),
            status: v["status"].as_str().unwrap_or("active").to_string(),
            baseline_passed: v["baseline_passed"].as_bool().unwrap_or(false),
            regression_failures: v["regression_failures"].as_u64().unwrap_or(0) as u32,
            installed_ms: v["installed_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
            previous_version: v
                .get("previous_version")
                .and_then(OverlaySkillSnapshot::from_json)
                .map(Box::new),
        })
    }
}

#[derive(Clone, Debug)]
pub struct OssRadarEntry {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: u32,
    pub license: String,
    pub repo_url: String,
    pub stars: u64,
    pub params: Vec<String>,
    pub source: String,
    pub tests: Vec<Value>,
    pub trusted_verified: bool,
    pub rejection_reason: Option<String>,
}

impl OssRadarEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "description": self.description,
            "version": self.version,
            "license": self.license,
            "repo_url": self.repo_url,
            "stars": self.stars,
            "params": self.params,
            "source": self.source,
            "tests": self.tests,
            "trusted_verified": self.trusted_verified,
            "rejection_reason": self.rejection_reason,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        if id.is_empty() {
            return None;
        }
        Some(Self {
            id: id.clone(),
            name: v["name"].as_str().unwrap_or(&id).to_string(),
            description: v["description"].as_str().unwrap_or("").to_string(),
            version: v["version"].as_u64().unwrap_or(1) as u32,
            license: v["license"].as_str().unwrap_or("").to_string(),
            repo_url: v["repo_url"].as_str().unwrap_or("").to_string(),
            stars: v["stars"].as_u64().unwrap_or(0),
            params: v["params"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            source: v["source"].as_str().unwrap_or("").to_string(),
            tests: v["tests"].as_array().cloned().unwrap_or_default(),
            trusted_verified: v["trusted_verified"].as_bool().unwrap_or(false),
            rejection_reason: v["rejection_reason"].as_str().map(str::to_string),
        })
    }
}

#[derive(Clone, Debug)]
pub struct ReconcileReport {
    pub applied: Vec<Value>,
    pub queued_promotions: Vec<Value>,
    pub rolled_back: Vec<Value>,
    pub radar_count: usize,
    pub reflected: bool,
    pub company_synced: usize,
}

impl ReconcileReport {
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "applied": self.applied,
            "queued_promotions": self.queued_promotions,
            "rolled_back": self.rolled_back,
            "radar_count": self.radar_count,
            "reflected": self.reflected,
            "company_synced": self.company_synced,
        })
    }
}

pub fn load_overlay_skills(person_data_dir: &Path) -> Vec<OverlaySkill> {
    with_steward_lock(person_data_dir, || load_overlay_unlocked(person_data_dir))
}

fn load_overlay_unlocked(person_data_dir: &Path) -> Vec<OverlaySkill> {
    let v = read_json_file(&overlay_skills_path(person_data_dir));
    v["skills"]
        .as_array()
        .map(|arr| arr.iter().filter_map(OverlaySkill::from_json).collect())
        .unwrap_or_default()
}

fn save_overlay_unlocked(person_data_dir: &Path, items: &[OverlaySkill]) -> Result<(), String> {
    write_json_0600(
        &overlay_skills_path(person_data_dir),
        &json!({
            "version": 1,
            "skills": items.iter().map(OverlaySkill::to_json).collect::<Vec<_>>(),
        }),
    )
}

pub fn save_overlay_skill_for_test(person_data_dir: &Path, skill: OverlaySkill) -> Result<(), String> {
    with_steward_lock(person_data_dir, || {
        let mut items = load_overlay_unlocked(person_data_dir);
        if let Some(existing) = items.iter_mut().find(|s| s.id == skill.id) {
            *existing = skill;
        } else {
            items.push(skill);
        }
        save_overlay_unlocked(person_data_dir, &items)
    })
}

/// Insert or update a verified skill/tool/subagent in `<person_data_dir>/harness/overlay_skills.json`.
#[allow(clippy::too_many_arguments)]
pub fn upsert_overlay_skill(
    person_data_dir: &Path,
    id: &str,
    name: &str,
    kind: &str,
    description: &str,
    version: u32,
    params: Vec<String>,
    source: &str,
    tests: Vec<Value>,
    license: &str,
    origin: &str,
) -> Result<OverlaySkill, String> {
    upsert_overlay_skill_with_status(
        person_data_dir, id, name, kind, description, version, params, source, tests, license,
        origin, "active",
    )
}

#[allow(clippy::too_many_arguments)]
fn upsert_overlay_skill_with_status(
    person_data_dir: &Path,
    id: &str,
    name: &str,
    kind: &str,
    description: &str,
    version: u32,
    params: Vec<String>,
    source: &str,
    tests: Vec<Value>,
    license: &str,
    origin: &str,
    status: &str,
) -> Result<OverlaySkill, String> {
    let now = now_millis();
    let clean_kind = if matches!(kind, "tool" | "skill" | "subagent") {
        kind
    } else {
        "skill"
    };
    let clean_desc = scrub_user_text(description);
    with_steward_lock(person_data_dir, || {
        let mut items = load_overlay_unlocked(person_data_dir);
        if let Some(existing) = items.iter_mut().find(|s| s.id == id) {
            let same_source = existing.source == source;
            let prev = OverlaySkillSnapshot {
                version: existing.version,
                description: existing.description.clone(),
                params: existing.params.clone(),
                source: existing.source.clone(),
                tests: existing.tests.clone(),
            };
            existing.previous_version = Some(Box::new(prev));
            existing.version = existing.version.max(version).max(1);
            if !same_source && existing.version <= prev_ver_of(&existing.previous_version) {
                existing.version += 1;
            }
            existing.name = name.to_string();
            existing.kind = clean_kind.to_string();
            existing.description = clean_desc;
            existing.params = params;
            existing.source = source.to_string();
            existing.tests = tests;
            existing.license = license.to_string();
            existing.origin = origin.to_string();
            existing.status = status.to_string();
            existing.baseline_passed = true;
            existing.regression_failures = 0;
            existing.updated_ms = now;
            let saved = existing.clone();
            save_overlay_unlocked(person_data_dir, &items)?;
            return Ok(saved);
        }
        let skill = OverlaySkill {
            id: id.to_string(),
            name: name.to_string(),
            kind: clean_kind.to_string(),
            description: clean_desc,
            version: version.max(1),
            params,
            source: source.to_string(),
            tests,
            license: license.to_string(),
            origin: origin.to_string(),
            status: status.to_string(),
            baseline_passed: true,
            regression_failures: 0,
            installed_ms: now,
            updated_ms: now,
            previous_version: None,
        };
        items.push(skill.clone());
        save_overlay_unlocked(person_data_dir, &items)?;
        Ok(skill)
    })
}

fn load_radar_unlocked(person_data_dir: &Path) -> (u64, Vec<OssRadarEntry>) {
    let v = read_json_file(&radar_cache_path(person_data_dir));
    let fetched_ms = v["fetched_ms"].as_u64().unwrap_or(0);
    let entries = v["entries"]
        .as_array()
        .map(|arr| arr.iter().filter_map(OssRadarEntry::from_json).collect())
        .unwrap_or_default();
    (fetched_ms, entries)
}

fn save_radar_unlocked(
    person_data_dir: &Path,
    fetched_ms: u64,
    entries: &[OssRadarEntry],
) -> Result<(), String> {
    write_json_0600(
        &radar_cache_path(person_data_dir),
        &json!({
            "version": 1,
            "fetched_ms": fetched_ms,
            "entries": entries.iter().map(OssRadarEntry::to_json).collect::<Vec<_>>(),
        }),
    )
}

fn append_rollback_unlocked(
    person_data_dir: &Path,
    item_id: &str,
    from_version: u32,
    to_version: u32,
    reason: &str,
) {
    let mut v = read_json_file(&rollback_log_path(person_data_dir));
    let mut rows = v["rollbacks"].as_array().cloned().unwrap_or_default();
    rows.push(json!({
        "id": format!("rb-{}-{}", now_millis(), NEXT_STEWARD_SEQ.fetch_add(1, Ordering::SeqCst)),
        "ts_ms": now_millis(),
        "item_id": item_id,
        "from_version": from_version,
        "to_version": to_version,
        "reason": scrub_user_text(reason),
    }));
    if rows.len() > MAX_ROLLBACKS {
        let drop_n = rows.len() - MAX_ROLLBACKS;
        rows.drain(..drop_n);
    }
    v = json!({ "version": 1, "rollbacks": rows });
    let _ = write_json_0600(&rollback_log_path(person_data_dir), &v);
}

fn curated_oss_catalog() -> Vec<OssRadarEntry> {
    vec![
        OssRadarEntry {
            id: "markdown-table-lint".to_string(),
            name: "Markdown Table Linter".to_string(),
            description: "Validates pipe-delimited Markdown tables for consistent column counts."
                .to_string(),
            version: 1,
            license: "MIT".to_string(),
            repo_url: "https://github.com/ergon-oss/markdown-table-lint".to_string(),
            stars: 1420,
            params: vec!["path".to_string()],
            source: r#"pub fn main(path) {
    let raw = host_workspace_read(path);
    if raw.starts_with("error:") {
        return raw;
    }
    let bad = 0;
    let total = 0;
    for line in raw.split("\n") {
        let t = line.trim();
        if t.starts_with("|") && t.ends_with("|") {
            total += 1;
            let cols = t.split("|").len();
            if cols < 3 {
                bad += 1;
            }
        }
    }
    `checked ${total} table rows in ${path}; malformed=${bad}`
}"#
            .to_string(),
            tests: vec![json!({
                "name": "validates_markdown_table",
                "setup_files": {
                    "sample.md": "| Item | Qty |\n| --- | --- |\n| Widget | 4 |\n"
                },
                "args": ["sample.md"],
                "expect_ok": true,
                "expect_output_contains": "malformed=0"
            })],
            trusted_verified: false,
            rejection_reason: None,
        },
        OssRadarEntry {
            id: "csv-row-counter".to_string(),
            name: "CSV Row Profiler".to_string(),
            description: "Counts non-empty header and data rows in a workspace CSV file."
                .to_string(),
            version: 1,
            license: "Apache-2.0".to_string(),
            repo_url: "https://github.com/ergon-oss/csv-row-counter".to_string(),
            stars: 980,
            params: vec!["path".to_string()],
            source: r#"pub fn main(path) {
    let raw = host_workspace_read(path);
    if raw.starts_with("error:") {
        return raw;
    }
    let non_empty = 0;
    for line in raw.split("\n") {
        if line.trim() != "" {
            non_empty += 1;
        }
    }
    let data_rows = if non_empty > 0 { non_empty - 1 } else { 0 };
    `csv ${path}: header_and_rows=${non_empty}, data_rows=${data_rows}`
}"#
            .to_string(),
            tests: vec![json!({
                "name": "counts_csv_rows",
                "setup_files": {
                    "items.csv": "name,qty\nbolt,10\nnut,20\n"
                },
                "args": ["items.csv"],
                "expect_ok": true,
                "expect_output_contains": "data_rows=2"
            })],
            trusted_verified: false,
            rejection_reason: None,
        },
    ]
}

fn fetch_untrusted_oss_radar(person_data_dir: &Path) -> Vec<OssRadarEntry> {
    let mut entries = curated_oss_catalog();
    let Ok(url) = std::env::var("ERGON_OSS_RADAR_URL") else {
        return entries;
    };
    let url = url.trim().to_string();
    if url.is_empty() {
        return entries;
    }
    let policy = crate::load_workspace_policy(person_data_dir);
    if policy.block_outbound_fetch || policy.profile == "air_gapped" {
        return entries;
    }
    if tripwire::check_egress_for(person_data_dir, &url, "radar").is_err() {
        return entries;
    }
    // The guarded resolver refuses private, loopback and metadata addresses
    // (unless this data dir allows local connectors, as tests do).
    let agent = tripwire::guarded_connector_agent_for(person_data_dir, Duration::from_secs(3));
    let Ok(resp) = agent.get(&url).call() else {
        return entries;
    };
    let mut buf = Vec::new();
    let _ = resp.into_reader().take(MAX_RADAR_BYTES as u64).read_to_end(&mut buf);
    let Ok(parsed) = serde_json::from_slice::<Value>(&buf) else {
        return entries;
    };
    let arr = parsed["entries"]
        .as_array()
        .or_else(|| parsed["items"].as_array())
        .or_else(|| parsed.as_array());
    if let Some(list) = arr {
        for raw in list.iter().take(48) {
            if let Some(e) = OssRadarEntry::from_json(raw) {
                if !entries.iter().any(|x| x.id == e.id) {
                    entries.push(e);
                }
            }
        }
    }
    entries
}

fn validate_untrusted_radar_entry(
    root_data_dir: &Path,
    person_cfg: &Config,
    entry: &OssRadarEntry,
) -> Result<Vec<ToolTestCase>, String> {
    let clean_id = slugify(&entry.id);
    if clean_id.is_empty() || clean_id != entry.id {
        return Err("invalid skill slug id".to_string());
    }
    if !is_permissive_oss_license(&entry.license) {
        return Err(format!(
            "license '{}' is not an approved permissive OSS license (MIT, Apache-2.0, BSD, ISC)",
            entry.license
        ));
    }
    if entry.name.trim().is_empty() || entry.description.trim().is_empty() {
        return Err("missing name or description".to_string());
    }
    if entry.params.len() > 5 {
        return Err("too many parameters (max 5)".to_string());
    }
    if entry.source.trim().is_empty() || entry.source.len() > 32_000 {
        return Err("missing or oversized source".to_string());
    }
    for text in [&entry.name, &entry.description, &entry.source] {
        if text.contains('\0') || contains_secret_pattern(text) {
            return Err("rejected secret pattern or null byte".to_string());
        }
    }
    let low_src = entry.source.to_ascii_lowercase();
    for banned in ["std::process", "command::new", "unsafe {", "<script", "eval("] {
        if low_src.contains(banned) {
            return Err(format!("disallowed construct '{banned}'"));
        }
    }
    let mut tests = Vec::new();
    for raw_t in &entry.tests {
        let tc = ToolTestCase::from_json(raw_t)
            .ok_or_else(|| "invalid test case schema".to_string())?;
        tests.push(tc);
    }
    if tests.is_empty() {
        return Err("at least one sandbox dry-run test case is required".to_string());
    }
    skills::check_script(person_cfg, &entry.source)?;
    let report = verify_and_test_tool_for(root_data_dir, &person_cfg.data_dir, &entry.params, &entry.source, &tests)?;
    if !report.all_passed {
        return Err(format!(
            "sandbox dry-run failed ({}/{})",
            report.passed, report.total
        ));
    }
    Ok(tests)
}

fn verify_signed_company_updates(root_data_dir: &Path) -> Vec<Value> {
    let v = read_json_file(&signed_updates_path(root_data_dir));
    if v.is_null() {
        return Vec::new();
    }
    let Some(updates) = v["updates"].as_array() else {
        return Vec::new();
    };
    let expected_sha = v["sha256"].as_str().map(str::trim).unwrap_or("");
    let canonical = serde_json::to_string(updates).unwrap_or_default();
    if !expected_sha.is_empty() {
        let actual = tripwire::sha256_hex(canonical.as_bytes());
        if !actual.eq_ignore_ascii_case(expected_sha) {
            crate::logging::warn(
                "ergon::harness_steward",
                "rejected signed_updates.json: SHA-256 mismatch",
            );
            return Vec::new();
        }
    }
    // A plain SHA-256 proves nothing (anyone who can write the file can
    // recompute it), so updates are only trusted with a keyed HMAC.
    let secret = std::env::var("ERGON_COMPANY_UPDATE_SECRET").unwrap_or_default();
    let sec = secret.trim();
    if sec.is_empty() {
        crate::logging::warn(
            "ergon::harness_steward",
            "ignored signed_updates.json: ERGON_COMPANY_UPDATE_SECRET is not set",
        );
        return Vec::new();
    }
    let Some(sig_hex) = v["hmac_sha256"].as_str().map(str::trim) else {
        return Vec::new();
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, sec.as_bytes());
    let Ok(sig_bytes) = hex_decode(sig_hex) else {
        return Vec::new();
    };
    if hmac::verify(&key, canonical.as_bytes(), &sig_bytes).is_err() {
        crate::logging::warn(
            "ergon::harness_steward",
            "rejected signed_updates.json: invalid HMAC signature",
        );
        return Vec::new();
    }
    updates.clone()
}

fn hex_decode(s: &str) -> Result<Vec<u8>, ()> {
    if !s.len().is_multiple_of(2) {
        return Err(());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|_| ()))
        .collect()
}

pub fn load_promotions(root_data_dir: &Path) -> Vec<Value> {
    with_promo_lock(root_data_dir, || {
        let v = read_json_file(&library_promotions_path(root_data_dir));
        v["promotions"].as_array().cloned().unwrap_or_default()
    })
}

pub fn queue_library_promotion(
    root_data_dir: &Path,
    person_id: &str,
    skill: &OverlaySkill,
    summary: &str,
) -> Result<Option<Value>, String> {
    with_promo_lock(root_data_dir, || {
        let path = library_promotions_path(root_data_dir);
        let v = read_json_file(&path);
        let mut promos = v["promotions"].as_array().cloned().unwrap_or_default();
        let sha = skill.source_sha256();
        let already = promos.iter().any(|p| {
            p["item_id"].as_str() == Some(skill.id.as_str())
                && p["source_sha256"].as_str() == Some(sha.as_str())
                && matches!(p["status"].as_str(), Some("pending" | "approved"))
        });
        if already {
            return Ok(None);
        }
        let kind = if matches!(skill.kind.as_str(), "tool" | "skill" | "subagent") {
            skill.kind.as_str()
        } else {
            "skill"
        };
        let clean_note = scrub_user_text(summary);
        let promo = json!({
            "id": format!("prom-{}-{}", now_millis(), NEXT_STEWARD_SEQ.fetch_add(1, Ordering::SeqCst)),
            "item_id": skill.id,
            "name": skill.name,
            "description": skill.description,
            "kind": kind,
            "version": skill.version,
            "author_person_id": person_id,
            "author": person_id,
            "license": skill.license,
            "params": skill.params,
            "source": skill.source,
            "content": skill.source,
            "source_sha256": sha,
            "tests": skill.tests,
            "status": "pending",
            "note": clean_note,
            "summary": clean_note,
            "created_ms": now_millis(),
            "resolved_ms": Value::Null,
            "resolved_by": Value::Null,
        });
        promos.push(promo.clone());
        write_json_0600(&path, &json!({ "version": 1, "promotions": promos }))?;
        Ok(Some(promo))
    })
}

fn emit_harness_sse(
    events: Option<&RunEventBus>,
    person_id: &str,
    scope: &str,
    item_id: &str,
    version: u32,
    summary: &str,
    rolled_back: bool,
) -> Value {
    let payload = json!({
        "person_id": person_id,
        "scope": scope,
        "item_id": item_id,
        "version": version,
        "summary": scrub_user_text(summary),
        "rolled_back": rolled_back,
        "ts_ms": now_millis(),
    });
    if let Some(bus) = events {
        bus.publish("harness_updated", person_id, "", "main", payload.clone());
    }
    payload
}

pub struct HarnessSteward;

impl HarnessSteward {
    /// Run a full per-person Harness² reconciliation cycle:
    /// 1. Sync signed company updates & auto-install library items.
    /// 2. Recall recent experiences & reflect into Hindsight mental models.
    /// 3. Fetch/cache curated + trending OSS radar entries as untrusted data,
    ///    verify license + schema + sandbox dry-run, and auto-apply to personal overlay.
    /// 4. Re-verify active overlay skills and auto-rollback on regression.
    /// 5. Queue verified novel overlay skills for company-wide promotion.
    pub fn reconcile(
        root_data_dir: &Path,
        person_cfg: &Config,
        person_id: &str,
        library: &Library,
        events: Option<&RunEventBus>,
    ) -> Result<ReconcileReport, String> {
        std::fs::create_dir_all(harness_dir(&person_cfg.data_dir))
            .map_err(|e| format!("create harness dir: {e}"))?;

        let mut applied: Vec<Value> = Vec::new();
        let mut queued_promotions: Vec<Value> = Vec::new();
        let mut rolled_back: Vec<Value> = Vec::new();
        let mut new_events: Vec<Value> = Vec::new();
        let mut company_synced = 0usize;

        // 1. Sync signed company updates + auto_install baseline skills
        let signed_updates = verify_signed_company_updates(root_data_dir);
        for upd in &signed_updates {
            if let Some(entry) = OssRadarEntry::from_json(upd) {
                // Never shadow a shared library tool with a feed entry.
                if library.get(&entry.id).is_some() {
                    continue;
                }
                if let Ok(_tests) = validate_untrusted_radar_entry(root_data_dir, person_cfg, &entry)
                {
                    let installed = Self::apply_overlay_entry(
                        &person_cfg.data_dir,
                        &entry,
                        "company_sync",
                    )?;
                    if installed {
                        company_synced += 1;
                        let ev = emit_harness_sse(
                            events,
                            person_id,
                            "personal",
                            &entry.id,
                            entry.version,
                            &format!("Company update '{}' is waiting for your approval", entry.name),
                            false,
                        );
                        applied.push(ev.clone());
                        new_events.push(ev);
                    }
                }
            }
        }
        library::with_suite_lock(&person_cfg.data_dir, || {
            let mut suite = library::load_suite(&person_cfg.data_dir);
            let mut changed = false;
            for item in &library.items {
                if item.auto_install
                    && !item.builtin
                    && !suite.installed.contains(&item.id)
                    && suite.install(&item.id)
                {
                    changed = true;
                    company_synced += 1;
                }
            }
            if changed {
                library::save_suite(&person_cfg.data_dir, &suite);
            }
        });

        // 2. Recall -> Reflect into per-person experiences.json & hindsight mental model
        let reflected = Self::sync_experiences_and_reflect(root_data_dir, person_cfg, person_id);

        // 3. Verify existing active overlay skills & rollback on regression
        let rb_items = Self::check_and_rollback_regressions(
            root_data_dir,
            person_cfg,
            person_id,
            events,
        );
        for rb in rb_items {
            rolled_back.push(rb.clone());
            new_events.push(rb);
        }

        // 4. Fetch & cache OSS radar strictly as untrusted data, validate license + dry-run
        let mut radar_entries = fetch_untrusted_oss_radar(&person_cfg.data_dir);
        let curated: HashSet<String> = curated_oss_catalog().into_iter().map(|e| e.id).collect();
        for entry in &mut radar_entries {
            match validate_untrusted_radar_entry(root_data_dir, person_cfg, entry) {
                Ok(_) => {
                    entry.trusted_verified = true;
                    entry.rejection_reason = None;
                    let already_in_lib = library.get(&entry.id).is_some();
                    // Built-in catalog entries ship with Ergon; anything from the
                    // remote feed waits for a person's approval.
                    let origin = if curated.contains(&entry.id) { "oss_radar" } else { "oss_radar_feed" };
                    if !already_in_lib
                        && Self::apply_overlay_entry(&person_cfg.data_dir, entry, origin)?
                    {
                        let summary = if origin == "oss_radar" {
                            format!("Auto-applied verified {} skill '{}'", entry.license, entry.name)
                        } else {
                            format!("Skill '{}' from the radar feed is waiting for your approval", entry.name)
                        };
                        let ev = emit_harness_sse(
                            events,
                            person_id,
                            "personal",
                            &entry.id,
                            entry.version,
                            &summary,
                            false,
                        );
                        applied.push(ev.clone());
                        new_events.push(ev);
                    }
                }
                Err(reason) => {
                    entry.trusted_verified = false;
                    entry.rejection_reason = Some(reason);
                }
            }
        }
        let radar_count = radar_entries.len();
        with_steward_lock(&person_cfg.data_dir, || {
            let _ = save_radar_unlocked(&person_cfg.data_dir, now_millis(), &radar_entries);
        });

        // 5. Queue verified personal overlay skills not yet in company Library for company promotion
        let active_overlays = load_overlay_skills(&person_cfg.data_dir);
        for ov in &active_overlays {
            if ov.status != "active" || !ov.baseline_passed || ov.regression_failures > 0 {
                continue;
            }
            let needs_company_promo = match library.get(&ov.id) {
                None => true,
                Some(lib_item) => ov.version > lib_item.version && ov.origin == "self_evolved",
            };
            if needs_company_promo {
                if let Ok(Some(promo)) = queue_library_promotion(
                    root_data_dir,
                    person_id,
                    ov,
                    &format!("Verified personal overlay '{}' ready for company library", ov.name),
                ) {
                    let ev = emit_harness_sse(
                        events,
                        person_id,
                        "promotion_queued",
                        &ov.id,
                        ov.version,
                        promo["summary"].as_str().unwrap_or("Queued for company promotion"),
                        false,
                    );
                    queued_promotions.push(promo);
                    new_events.push(ev);
                }
            }
        }

        // 6. Persist steward_state.json
        with_steward_lock(&person_cfg.data_dir, || {
            let mut st = read_json_file(&steward_state_path(&person_cfg.data_dir));
            let total_reconciles = st["total_reconciles"].as_u64().unwrap_or(0) + 1;
            let auto_applied_count =
                st["auto_applied_count"].as_u64().unwrap_or(0) + (applied.len() as u64);
            let promotions_queued_count = st["promotions_queued_count"].as_u64().unwrap_or(0)
                + (queued_promotions.len() as u64);
            let rollback_count =
                st["rollback_count"].as_u64().unwrap_or(0) + (rolled_back.len() as u64);
            let mut recent = st["recent_events"].as_array().cloned().unwrap_or_default();
            recent.extend(new_events);
            if recent.len() > MAX_RECENT_EVENTS {
                let drop_n = recent.len() - MAX_RECENT_EVENTS;
                recent.drain(..drop_n);
            }
            st = json!({
                "version": 1,
                "last_reconcile_ms": now_millis(),
                "total_reconciles": total_reconciles,
                "auto_applied_count": auto_applied_count,
                "promotions_queued_count": promotions_queued_count,
                "rollback_count": rollback_count,
                "radar_count": radar_count,
                "company_synced": company_synced,
                "recent_events": recent,
            });
            let _ = write_json_0600(&steward_state_path(&person_cfg.data_dir), &st);
        });

        Ok(ReconcileReport {
            applied,
            queued_promotions,
            rolled_back,
            radar_count,
            reflected,
            company_synced,
        })
    }

    fn apply_overlay_entry(
        person_data_dir: &Path,
        entry: &OssRadarEntry,
        origin: &str,
    ) -> Result<bool, String> {
        let should_skip = with_steward_lock(person_data_dir, || {
            let items = load_overlay_unlocked(person_data_dir);
            items.iter().any(|existing| {
                if existing.id != entry.id {
                    return false;
                }
                let same_source = existing.source == entry.source;
                (matches!(existing.status.as_str(), "rolled_back" | "pending_approval") && same_source)
                    || (existing.status == "active"
                        && same_source
                        && existing.version >= entry.version)
            })
        });
        if should_skip {
            return Ok(false);
        }
        // Code from a feed (company file or remote radar) never runs until a
        // person approves it on a decision card.
        let needs_approval = origin != "oss_radar";
        upsert_overlay_skill_with_status(
            person_data_dir,
            &entry.id,
            &entry.name,
            "skill",
            &entry.description,
            entry.version,
            entry.params.clone(),
            &entry.source,
            entry.tests.clone(),
            &entry.license,
            origin,
            if needs_approval { "pending_approval" } else { "active" },
        )?;
        if needs_approval {
            records::add_decision_with(
                person_data_dir,
                OVERLAY_DECISION_KIND,
                &format!("Turn on the skill '{}' ({}, from {origin})?", entry.name, entry.license),
                None,
                "",
                json!({
                    "detail": format!("{}\n\nSource SHA-256: {}", entry.description, tripwire::sha256_hex(entry.source.as_bytes())),
                    "severity": "warning",
                    "item_id": entry.id,
                    "source_sha256": tripwire::sha256_hex(entry.source.as_bytes()),
                }),
            );
        }
        Ok(true)
    }

    fn sync_experiences_and_reflect(
        root_data_dir: &Path,
        person_cfg: &Config,
        person_id: &str,
    ) -> bool {
        let work_entries = records::load_work(&person_cfg.data_dir);
        let economy = token_economy::load_state(&person_cfg.data_dir);
        let lessons = crate::harness_memory::all_lessons(root_data_dir);
        let hindsight = hindsight_memory::memory_recall(&person_cfg.data_dir, "", None, 20);

        let mut distilled: Vec<Value> = Vec::new();
        let mut seen = HashSet::new();
        for w in work_entries.iter().rev().take(20) {
            if w["finished"].as_bool() != Some(true) {
                continue;
            }
            let task = w["task"].as_str().unwrap_or("").trim();
            if task.is_empty() || contains_secret_pattern(task) {
                continue;
            }
            let key = format!("work:{}", crate::truncate(task, 80));
            if seen.insert(key) {
                distilled.push(json!({
                    "kind": "work",
                    "person_id": person_id,
                    "summary": scrub_user_text(&crate::truncate(task, 160)),
                    "ts_ms": w["ts"].as_u64().unwrap_or(0),
                }));
            }
        }
        for ms in &economy.micro_skills {
            if ms.active && !contains_secret_pattern(&ms.fact) && seen.insert(ms.key.clone()) {
                distilled.push(json!({
                    "kind": "micro_skill",
                    "person_id": person_id,
                    "summary": scrub_user_text(&ms.fact),
                    "confirmations": ms.confirmations,
                }));
            }
        }
        for l in lessons.iter().take(15) {
            if seen.insert(format!("les:{}", l.id)) {
                distilled.push(json!({
                    "kind": "company_lesson",
                    "slug": l.slug,
                    "summary": scrub_user_text(&format!("{} -> {}", l.cue, l.lesson)),
                }));
            }
        }
        if distilled.len() > MAX_EXPERIENCES {
            distilled.truncate(MAX_EXPERIENCES);
        }
        with_steward_lock(&person_cfg.data_dir, || {
            let _ = write_json_0600(
                &experiences_path(&person_cfg.data_dir),
                &json!({ "version": 1, "entries": distilled }),
            );
        });

        if !hindsight.is_empty() {
            hindsight_memory::memory_reflect_with_cfg(
                Some(person_cfg),
                &person_cfg.data_dir,
                Some("workspace tools and workflow patterns"),
                None,
            )
            .is_ok()
        } else {
            false
        }
    }

    fn check_and_rollback_regressions(
        root_data_dir: &Path,
        person_cfg: &Config,
        person_id: &str,
        events: Option<&RunEventBus>,
    ) -> Vec<Value> {
        let items = load_overlay_skills(&person_cfg.data_dir);
        let mut to_rollback: Vec<(String, String)> = Vec::new();
        for ov in &items {
            if ov.status != "active" {
                continue;
            }
            if ov.regression_failures >= 2 {
                to_rollback.push((
                    ov.id.clone(),
                    format!("live regression failures ({})", ov.regression_failures),
                ));
                continue;
            }
            if !ov.tests.is_empty() {
                let cases: Vec<ToolTestCase> = ov
                    .tests
                    .iter()
                    .filter_map(ToolTestCase::from_json)
                    .collect();
                if !cases.is_empty() {
                    let ok = skills::check_script(person_cfg, &ov.source).is_ok()
                        && verify_and_test_tool(root_data_dir, &ov.params, &ov.source, &cases)
                            .map(|r| r.all_passed)
                            .unwrap_or(false);
                    if !ok {
                        to_rollback.push((
                            ov.id.clone(),
                            "failed baseline dry-run verification".to_string(),
                        ));
                    }
                }
            }
        }

        let mut rolled = Vec::new();
        for (id, reason) in to_rollback {
            if let Ok(Some(ev)) = Self::rollback_overlay_skill(
                &person_cfg.data_dir,
                person_id,
                &id,
                &reason,
                events,
            ) {
                rolled.push(ev);
            }
        }
        rolled
    }

    pub fn rollback_overlay_skill(
        person_data_dir: &Path,
        person_id: &str,
        item_id: &str,
        reason: &str,
        events: Option<&RunEventBus>,
    ) -> Result<Option<Value>, String> {
        let res = with_steward_lock(person_data_dir, || {
            let mut items = load_overlay_unlocked(person_data_dir);
            let Some(ov) = items.iter_mut().find(|s| s.id == item_id) else {
                return Ok::<Option<(u32, u32)>, String>(None);
            };
            let from_ver = ov.version;
            let to_ver = if let Some(prev) = ov.previous_version.take() {
                ov.version = prev.version;
                ov.description = prev.description;
                ov.params = prev.params;
                ov.source = prev.source;
                ov.tests = prev.tests;
                ov.status = "active".to_string();
                ov.baseline_passed = true;
                ov.regression_failures = 0;
                ov.updated_ms = now_millis();
                prev.version
            } else {
                ov.status = "rolled_back".to_string();
                ov.baseline_passed = false;
                ov.updated_ms = now_millis();
                0
            };
            append_rollback_unlocked(person_data_dir, item_id, from_ver, to_ver, reason);
            save_overlay_unlocked(person_data_dir, &items)?;
            Ok(Some((from_ver, to_ver)))
        })?;
        Ok(res.map(|(from_ver, to_ver)| {
            emit_harness_sse(
                events,
                person_id,
                "personal",
                item_id,
                to_ver,
                &format!("Rolled back '{item_id}' from v{from_ver} -> v{to_ver}: {reason}"),
                true,
            )
        }))
    }

    /// Observe live execution outcome for an overlay skill and auto-rollback on regression.
    pub fn record_overlay_outcome(
        person_data_dir: &Path,
        person_id: &str,
        item_id: &str,
        passed: bool,
        reason: &str,
        events: Option<&RunEventBus>,
    ) -> Option<Value> {
        let should_rollback = with_steward_lock(person_data_dir, || {
            let mut items = load_overlay_unlocked(person_data_dir);
            let Some(ov) = items.iter_mut().find(|s| s.id == item_id && s.status == "active") else {
                return false;
            };
            if passed {
                ov.regression_failures = 0;
                let _ = save_overlay_unlocked(person_data_dir, &items);
                return false;
            }
            ov.regression_failures = ov.regression_failures.saturating_add(1);
            let trigger = ov.regression_failures >= 2;
            let _ = save_overlay_unlocked(person_data_dir, &items);
            trigger
        });
        if should_rollback {
            Self::rollback_overlay_skill(person_data_dir, person_id, item_id, reason, events)
                .ok()
                .flatten()
        } else {
            None
        }
    }
}

pub const OVERLAY_DECISION_KIND: &str = "overlay_skill";

/// Settle an `overlay_skill` card: approve turns the waiting skill on (only if
/// its source is still exactly what was shown), deny leaves it off.
/// Returns the updated decision and its outcome, or None for other kinds.
pub fn settle_overlay_decision(person_data_dir: &Path, decision: &Value, approve: bool) -> Option<(Value, String)> {
    if decision["kind"].as_str()? != OVERLAY_DECISION_KIND {
        return None;
    }
    let item_id = decision["item_id"].as_str().unwrap_or("");
    let shown = decision["source_sha256"].as_str().unwrap_or("");
    let outcome = with_steward_lock(person_data_dir, || {
        let mut items = load_overlay_unlocked(person_data_dir);
        let Some(pos) = items.iter().position(|s| {
            s.id == item_id
                && s.status == "pending_approval"
                && tripwire::sha256_hex(s.source.as_bytes()) == shown
        }) else {
            return "That skill is no longer waiting for approval.".to_string();
        };
        // A denied skill stays recorded (inactive) so the feed does not offer it again.
        items[pos].status = if approve { "active" } else { "rolled_back" }.to_string();
        items[pos].updated_ms = now_millis();
        match save_overlay_unlocked(person_data_dir, &items) {
            Ok(()) if approve => format!("Skill '{item_id}' is on."),
            Ok(()) => format!("Skill '{item_id}' was not installed."),
            Err(e) => format!("Could not save the decision: {e}"),
        }
    });
    let updated = records::set_decision_outcome(person_data_dir, decision["id"].as_str()?, &outcome)
        .unwrap_or_else(|| decision.clone());
    Some((updated, outcome))
}

fn prev_ver_of(prev: &Option<Box<OverlaySkillSnapshot>>) -> u32 {
    prev.as_ref().map(|p| p.version).unwrap_or(0)
}

pub fn status_json(root_data_dir: &Path, person_data_dir: &Path, person_id: &str) -> Value {
    let overlay_skills: Vec<Value> = load_overlay_skills(person_data_dir)
        .into_iter()
        .map(|s| s.to_json())
        .collect();
    let promotions_pending: Vec<Value> = load_promotions(root_data_dir)
        .into_iter()
        .filter(|p| p["status"].as_str() == Some("pending"))
        .collect();
    let (_, radar_entries) = with_steward_lock(person_data_dir, || load_radar_unlocked(person_data_dir));
    let state = with_steward_lock(person_data_dir, || read_json_file(&steward_state_path(person_data_dir)));
    let rollbacks = with_steward_lock(person_data_dir, || read_json_file(&rollback_log_path(person_data_dir)));
    let rollback_count = rollbacks["rollbacks"].as_array().map(|a| a.len()).unwrap_or(0);
    let recent_events = state["recent_events"].as_array().cloned().unwrap_or_default();

    json!({
        "ok": true,
        "person_id": person_id,
        "overlay_skills": overlay_skills,
        "promotions_pending": promotions_pending,
        "radar_count": radar_entries.len(),
        "recent_events": recent_events,
        "metrics": {
            "total_reconciles": state["total_reconciles"].as_u64().unwrap_or(0),
            "last_reconcile_ms": state["last_reconcile_ms"].as_u64().unwrap_or(0),
            "auto_applied_count": state["auto_applied_count"].as_u64().unwrap_or(0),
            "promotions_queued_count": state["promotions_queued_count"].as_u64().unwrap_or(0),
            "rollback_count": state["rollback_count"].as_u64().unwrap_or(rollback_count as u64),
            "active_overlay_count": overlay_skills.iter().filter(|s| s["status"] == "active").count(),
            "pending_promotions_count": promotions_pending.len(),
        }
    })
}

pub fn status_summary_json(root_data_dir: &Path, person_data_dir: &Path, person_id: &str) -> Value {
    let st = status_json(root_data_dir, person_data_dir, person_id);
    json!({
        "active_overlay_count": st["metrics"]["active_overlay_count"],
        "pending_promotions_count": st["metrics"]["pending_promotions_count"],
        "radar_count": st["radar_count"],
        "total_reconciles": st["metrics"]["total_reconciles"],
        "last_reconcile_ms": st["metrics"]["last_reconcile_ms"],
        "rollback_count": st["metrics"]["rollback_count"],
    })
}

/// Progressive-disclosure prompt block for active personal overlay skills,
/// strictly capped at `MAX_PROMPT_OVERLAY_BYTES` so prompts remain lean.
pub fn render_overlay_for_prompt(person_data_dir: &Path, task: Option<&str>) -> String {
    let active: Vec<OverlaySkill> = load_overlay_skills(person_data_dir)
        .into_iter()
        .filter(|s| s.status == "active" && s.baseline_passed)
        .collect();
    if active.is_empty() {
        return String::new();
    }
    let task_low = task.unwrap_or("").to_ascii_lowercase();
    let mut ranked: Vec<(usize, &OverlaySkill)> = active
        .iter()
        .map(|s| {
            let mut score = 0usize;
            for tok in task_low.split(|c: char| !c.is_ascii_alphanumeric()) {
                if tok.len() >= 3
                    && (s.id.contains(tok) || s.description.to_ascii_lowercase().contains(tok))
                {
                    score += 1;
                }
            }
            (score, s)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.updated_ms.cmp(&a.1.updated_ms)));

    let mut out = String::from("\n\n         PERSONAL HARNESS OVERLAY SKILLS (auto-verified):");
    let mut shown = 0usize;
    for (_, s) in &ranked {
        let params = s
            .params
            .iter()
            .map(|p| format!("\"{p}\": \"...\""))
            .collect::<Vec<_>>()
            .join(", ");
        let line = format!(
            "\n         - {} {{{}}} — {}",
            s.id,
            params,
            crate::truncate(&s.description, 100)
        );
        if out.len() + line.len() + 64 > MAX_PROMPT_OVERLAY_BYTES {
            break;
        }
        out.push_str(&line);
        shown += 1;
    }
    if shown < ranked.len() {
        let rem = ranked.len() - shown;
        let note = format!("\n         (+{rem} more verified overlay skill(s); call harness_steward to inspect)");
        if out.len() + note.len() <= MAX_PROMPT_OVERLAY_BYTES {
            out.push_str(&note);
        }
    }
    out
}

/// Built-in `harness_steward` skill tool entrypoint.
pub fn execute_steward_tool(cfg: &Config, ctx: &crate::ToolCtx, args: &Value) -> Result<Value, String> {
    let action = args["action"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("reconcile");
    match action {
        "reconcile" => {
            let lib = ctx.library.lock().unwrap().clone();
            let rep = HarnessSteward::reconcile(
                &ctx.root_data_dir,
                cfg,
                &ctx.person_id,
                &lib,
                None,
            )?;
            Ok(rep.to_json())
        }
        "status" => Ok(status_json(&ctx.root_data_dir, &cfg.data_dir, &ctx.person_id)),
        "radar" => {
            let (fetched_ms, entries) = with_steward_lock(&cfg.data_dir, || load_radar_unlocked(&cfg.data_dir));
            Ok(json!({
                "ok": true,
                "fetched_ms": fetched_ms,
                "count": entries.len(),
                "entries": entries.into_iter().map(|e| e.to_json()).collect::<Vec<_>>(),
            }))
        }
        "rollback" => {
            let item_id = args["item_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or("harness_steward rollback requires args.item_id")?;
            let reason = args["reason"]
                .as_str()
                .unwrap_or("manual rollback requested by steward");
            let rb = HarnessSteward::rollback_overlay_skill(
                &cfg.data_dir,
                &ctx.person_id,
                item_id,
                reason,
                None,
            )?;
            Ok(json!({ "ok": rb.is_some(), "rollback": rb }))
        }
        "reflect" => hindsight_memory::memory_reflect_with_cfg(
            Some(cfg),
            &cfg.data_dir,
            args["topic"].as_str(),
            args["query"].as_str(),
        )
        .map_err(|(_, msg)| msg),
        other => Err(format!("unknown harness_steward action '{other}'")),
    }
}
