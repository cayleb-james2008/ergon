//! Channel registry, code-span stripping, status markers, and exact `@mention` routing.

use crate::records::now_millis;
use crate::tools::{atomic_write_bytes_with_mode, truncate};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelInfo {
    pub name: String,
    pub topic: String,
    pub created_by: String,
    pub created_ms: u64,
    pub archived: bool,
}

impl ChannelInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "topic": self.topic,
            "created_by": self.created_by,
            "created_ms": self.created_ms,
            "archived": self.archived,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let name = v["name"].as_str()?.trim().to_string();
        if name.is_empty() {
            return None;
        }
        Some(Self {
            name,
            topic: v["topic"].as_str().unwrap_or("").to_string(),
            created_by: v["created_by"].as_str().unwrap_or("coordinator").to_string(),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            archived: v["archived"].as_bool().unwrap_or(false),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct ChannelRegistry {
    pub channels: BTreeMap<String, ChannelInfo>,
}

impl ChannelRegistry {
    pub fn with_main() -> Self {
        let mut reg = Self::default();
        reg.ensure_main();
        reg
    }

    pub fn ensure_main(&mut self) {
        self.channels
            .entry("main".to_string())
            .or_insert_with(|| ChannelInfo {
                name: "main".to_string(),
                topic: "Swarm-wide decisions, cross-area asks, and final results".to_string(),
                created_by: "coordinator".to_string(),
                created_ms: 0,
                archived: false,
            });
    }

    pub fn to_json(&self) -> Value {
        let items: Vec<Value> = self.channels.values().map(ChannelInfo::to_json).collect();
        json!({ "channels": items })
    }

    pub fn from_json(v: &Value) -> Self {
        let mut reg = Self::default();
        if let Some(arr) = v["channels"].as_array() {
            for item in arr {
                if let Some(info) = ChannelInfo::from_json(item) {
                    reg.channels.insert(info.name.clone(), info);
                }
            }
        }
        reg.ensure_main();
        reg
    }
}

pub fn channels_path(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("channels.json")
}

pub fn load_channels(swarm_dir: &Path) -> ChannelRegistry {
    let path = channels_path(swarm_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return ChannelRegistry::with_main();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return ChannelRegistry::with_main();
    };
    ChannelRegistry::from_json(&v)
}

pub fn save_channels(swarm_dir: &Path, reg: &ChannelRegistry) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&reg.to_json())
        .map_err(|e| format!("serialize channels.json: {e}"))?;
    atomic_write_bytes_with_mode(&channels_path(swarm_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save channels.json: {e}"))
}

/// Normalize and validate a channel name (`^[a-z0-9][a-z0-9_-]{0,23}$`), stripping an optional leading `#`.
pub fn normalize_channel_name(raw: &str) -> Result<String, String> {
    let s = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if !is_valid_ident(s) {
        return Err(format!(
            "invalid channel name '{raw}': must match ^[a-z0-9][a-z0-9_-]{{0,23}}$"
        ));
    }
    Ok(s.to_string())
}

/// Strict lowercase identifier check: `^[a-z0-9][a-z0-9_-]{0,23}$`.
pub fn is_valid_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.is_empty() || bytes.len() > 24 {
        return false;
    }
    if !matches!(bytes[0], b'a'..=b'z' | b'0'..=b'9') {
        return false;
    }
    bytes
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_'))
}

/// Strict lowercase worker role name validation, forbidding `all`, `coordinator`, and `coordinator-*`.
pub fn validate_worker_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if !is_valid_ident(name) {
        return Err(format!(
            "invalid worker name '{raw}': must match ^[a-z0-9][a-z0-9_-]{{0,23}}$"
        ));
    }
    if name == "all" || name == "coordinator" || name.starts_with("coordinator-") {
        return Err(format!(
            "worker name '{name}' is reserved (all, coordinator, coordinator-* are forbidden)"
        ));
    }
    Ok(name.to_string())
}

/// Strip fenced code blocks (```` ``` ```` / `~~~`) and inline code spans (`` `...` ``)
/// so status markers (`[done]`, `[blocked]`, `[stall]`) and `@mentions` inside code examples
/// are never falsely matched.
pub fn strip_code_spans(text: &str) -> String {
    let mut no_fenced = String::with_capacity(text.len());
    let mut in_fence: Option<(u8, usize)> = None;

    for segment in text.split_inclusive('\n') {
        let line_no_nl = segment.strip_suffix('\n').unwrap_or(segment);
        let trimmed = line_no_nl.trim_start();
        let fence_run = if trimmed.starts_with("```") {
            let count = trimmed.bytes().take_while(|&b| b == b'`').count();
            Some((b'`', count))
        } else if trimmed.starts_with("~~~") {
            let count = trimmed.bytes().take_while(|&b| b == b'~').count();
            Some((b'~', count))
        } else {
            None
        };

        if let Some((fch, flen)) = in_fence {
            if let Some((ch, len)) = fence_run {
                if ch == fch && len >= flen && trimmed[len..].trim().is_empty() {
                    in_fence = None;
                }
            }
            if segment.ends_with('\n') {
                no_fenced.push('\n');
            }
            continue;
        }

        if let Some((ch, len)) = fence_run {
            in_fence = Some((ch, len));
            if segment.ends_with('\n') {
                no_fenced.push('\n');
            }
            continue;
        }
        no_fenced.push_str(segment);
    }

    // Strip inline code spans (`...`, ``...``, etc.) line-by-line or across text.
    let bytes = no_fenced.as_bytes();
    let mut out = String::with_capacity(no_fenced.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let tick_start = i;
            while i < bytes.len() && bytes[i] == b'`' {
                i += 1;
            }
            let tick_len = i - tick_start;
            let mut search = i;
            let mut closed_end = None;
            while search < bytes.len() {
                if bytes[search] == b'`' {
                    let close_start = search;
                    while search < bytes.len() && bytes[search] == b'`' {
                        search += 1;
                    }
                    if search - close_start == tick_len {
                        closed_end = Some(search);
                        break;
                    }
                } else {
                    search += 1;
                }
            }
            if let Some(end_idx) = closed_end {
                out.push(' ');
                i = end_idx;
            } else {
                out.push_str(&no_fenced[tick_start..i]);
            }
        } else {
            let ch = no_fenced[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusMarkers {
    pub is_done: bool,
    pub is_blocked: bool,
    pub is_stall: bool,
}

/// Extract `[done]`, `[blocked]`, `[stall]` markers after ignoring `kind: "brief"`
/// and stripping fenced/inline code spans.
pub fn extract_status_markers(kind: &str, text: &str) -> StatusMarkers {
    if kind.eq_ignore_ascii_case("brief") {
        return StatusMarkers::default();
    }
    let cleaned = strip_code_spans(text).to_ascii_lowercase();
    StatusMarkers {
        is_done: contains_marker(&cleaned, "[done]"),
        is_blocked: contains_marker(&cleaned, "[blocked]"),
        is_stall: contains_marker(&cleaned, "[stall]"),
    }
}

fn contains_marker(lower_cleaned: &str, marker: &str) -> bool {
    let mut start = 0usize;
    while let Some(pos) = lower_cleaned[start..].find(marker) {
        let abs = start + pos;
        let left_ok = abs == 0
            || !lower_cleaned.as_bytes()[abs - 1].is_ascii_alphanumeric();
        let right = abs + marker.len();
        let right_ok = right >= lower_cleaned.len()
            || !lower_cleaned.as_bytes()[right].is_ascii_alphanumeric();
        if left_ok && right_ok {
            return true;
        }
        start = abs + marker.len();
    }
    false
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedMentions {
    pub mentions_all: bool,
    pub names: BTreeSet<String>,
    pub channels: BTreeSet<String>,
}

fn is_mention_boundary(b: u8) -> bool {
    !(b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

fn is_ident_char(b: u8) -> bool {
    matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_')
}

/// Parse `@name`, `@prefix`, `@all`, and `@#channel` mentions after stripping code spans.
pub fn parse_mentions(text: &str) -> ParsedMentions {
    let cleaned = strip_code_spans(text);
    let bytes = cleaned.as_bytes();
    let mut parsed = ParsedMentions::default();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            let left_ok = i == 0 || is_mention_boundary(bytes[i - 1]);
            if left_ok && i + 1 < bytes.len() {
                if bytes[i + 1] == b'#' {
                    let start = i + 2;
                    let mut end = start;
                    while end < bytes.len() && is_ident_char(bytes[end]) {
                        end += 1;
                    }
                    if end > start {
                        let tok = &cleaned[start..end];
                        if is_valid_ident(tok) {
                            parsed.channels.insert(tok.to_string());
                        }
                        i = end;
                        continue;
                    }
                } else {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len() && is_ident_char(bytes[end]) {
                        end += 1;
                    }
                    if end > start {
                        let tok = &cleaned[start..end];
                        if tok == "all" {
                            parsed.mentions_all = true;
                        } else if is_valid_ident(tok) {
                            parsed.names.insert(tok.to_string());
                        }
                        i = end;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    parsed
}

/// Returns true if `member_name` matches `mention_token` either exactly
/// or as `<mention_token>-<positive_int>` for sharded `<name>-1..k` groups.
pub fn mention_matches_member(mention_token: &str, member_name: &str) -> bool {
    if mention_token == member_name {
        return true;
    }
    if let Some(rest) = member_name.strip_prefix(mention_token) {
        if let Some(suffix) = rest.strip_prefix('-') {
            if !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_digit()) {
                return suffix.parse::<usize>().is_ok_and(|n| n >= 1);
            }
        }
    }
    false
}

/// Determine whether a posted board message should wake a target member.
#[allow(clippy::too_many_arguments)]
pub fn message_wakes_member(
    msg_agent: &str,
    msg_channel: &str,
    msg_text: &str,
    member_name: &str,
    member_role: &str,
    member_channels: &[String],
    wake_mode: &str,
    channel_reg: &ChannelRegistry,
) -> bool {
    if msg_agent == member_name {
        return false;
    }
    let parsed = parse_mentions(msg_text);
    if parsed.mentions_all {
        return true;
    }
    if parsed
        .names
        .iter()
        .any(|m| mention_matches_member(m, member_name))
    {
        return true;
    }
    let sees_all_channels = matches!(member_role, "coordinator" | "monitor" | "narrator");
    for ch in &parsed.channels {
        if ch == "main" {
            continue;
        }
        if let Some(info) = channel_reg.channels.get(ch) {
            if !info.archived
                && (sees_all_channels || member_channels.iter().any(|mc| mc == ch))
            {
                return true;
            }
        }
    }
    if wake_mode == "any" {
        return msg_channel == "main"
            || sees_all_channels
            || member_channels.iter().any(|mc| mc == msg_channel);
    }
    false
}

/// Create a new channel in `channels.json`.
pub fn create_channel(
    swarm_dir: &Path,
    raw_channel: &str,
    topic: &str,
    created_by: &str,
) -> Result<ChannelInfo, String> {
    let name = normalize_channel_name(raw_channel)?;
    if name == "main" {
        return Err("channel 'main' already exists".to_string());
    }
    let mut reg = load_channels(swarm_dir);
    if reg.channels.contains_key(&name) {
        return Err(format!("channel '#{name}' already exists"));
    }
    let info = ChannelInfo {
        name: name.clone(),
        topic: truncate(topic.trim(), 160),
        created_by: created_by.to_string(),
        created_ms: now_millis(),
        archived: false,
    };
    reg.channels.insert(name, info.clone());
    save_channels(swarm_dir, &reg)?;
    Ok(info)
}

/// Archive an existing topic channel (`main` cannot be archived).
pub fn archive_channel(swarm_dir: &Path, raw_channel: &str) -> Result<ChannelInfo, String> {
    let name = normalize_channel_name(raw_channel)?;
    if name == "main" {
        return Err("channel 'main' cannot be archived".to_string());
    }
    let mut reg = load_channels(swarm_dir);
    let info = reg
        .channels
        .get_mut(&name)
        .ok_or_else(|| format!("channel '#{name}' not found"))?;
    info.archived = true;
    let cloned = info.clone();
    save_channels(swarm_dir, &reg)?;
    Ok(cloned)
}
