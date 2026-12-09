//! Automated full-instance `ERGON_DATA_DIR` backup, offline verification,
//! retention pruning, offsite replication (local folder & S3 SigV4), and
//! atomic verified restore.
//!
//! Uses only crates already in `Cargo.toml` (`miniz_oxide`, `sha2`, `ureq`,
//! `serde_json`) plus `crate::tripwire::hmac_sha256` and `crate::docs::crc32`.

use crate::audit_bundle::EvidenceVerification;
use crate::docs::crc32;
use crate::receipts::sha256_hex;
use crate::tools::{atomic_write_bytes, atomic_write_bytes_with_mode};
use crate::tripwire::hmac_sha256;
use crate::{records, sandbox_path_resolving};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BACKUP_MANIFEST_SCHEMA: &str = "ergon.backup_manifest.v1";
pub const BACKUP_MANIFEST_NAME: &str = "backup-manifest.json";
pub const BACKUP_CONFIG_FILE: &str = "backup_config.json";
pub const BACKUP_STATE_FILE: &str = "backup_state.json";
pub const DEFAULT_INTERVAL_HOURS: u64 = 24;
pub const DEFAULT_RETENTION_COUNT: usize = 14;
pub const DEFAULT_S3_REGION: &str = "us-east-1";
pub const DEFAULT_S3_PREFIX: &str = "ergon-backups";

// 100 people with a long history keep about 20,000 files; this leaves room for a thousand.
const MAX_BACKUP_ENTRIES: usize = 1_000_000;
const MAX_BACKUP_ENTRY_BYTES: usize = 128 * 1024 * 1024;
/// A file is stored in pieces of this size, each its own zip entry, so memory never follows file size.
const BACKUP_CHUNK_BYTES: usize = 32 * 1024 * 1024;
/// The manifest lists every file (about 230 bytes each), so it may outgrow other entries.
const MAX_MANIFEST_BYTES: usize = 512 * 1024 * 1024;
/// Restore-side zip-bomb guard on total inflated bytes. Backups themselves are
/// streamed and have no size cap beyond free disk (ZIP64 past 4 GiB).
const MAX_BACKUP_TOTAL_BYTES: u64 = 256 * 1024 * 1024 * 1024;
/// A `.part` temp older than this belongs to a crashed run, not a live one
/// (a live run keeps writing or verifying it).
const STALE_TEMP_MS: u64 = 60 * 60 * 1000;

static BACKUP_SEQ: AtomicU64 = AtomicU64::new(0);

// ---------------------------------------------------------------------------
// Configuration & State
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupOffsiteConfig {
    /// `"none"`, `"folder"`, or `"s3"`.
    pub kind: String,
    pub folder_path: Option<String>,
    pub s3_endpoint: Option<String>,
    pub s3_bucket: Option<String>,
    pub s3_region: String,
    pub s3_prefix: String,
    pub s3_path_style: bool,
}

impl Default for BackupOffsiteConfig {
    fn default() -> Self {
        Self {
            kind: "none".to_string(),
            folder_path: None,
            s3_endpoint: None,
            s3_bucket: None,
            s3_region: DEFAULT_S3_REGION.to_string(),
            s3_prefix: DEFAULT_S3_PREFIX.to_string(),
            s3_path_style: true,
        }
    }
}

impl BackupOffsiteConfig {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "folder_path": self.folder_path.as_deref().unwrap_or(""),
            "s3_endpoint": self.s3_endpoint.as_deref().unwrap_or(""),
            "s3_bucket": self.s3_bucket.as_deref().unwrap_or(""),
            "s3_region": self.s3_region,
            "s3_prefix": self.s3_prefix,
            "s3_path_style": self.s3_path_style,
            "s3_credentials_configured": s3_credentials_from_env().is_some(),
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let mut cfg = Self::default();
        if let Some(k) = v["kind"].as_str() {
            let low = k.trim().to_ascii_lowercase();
            if matches!(low.as_str(), "none" | "folder" | "s3") {
                cfg.kind = low;
            }
        }
        cfg.folder_path = non_empty_str(v["folder_path"].as_str());
        cfg.s3_endpoint = non_empty_str(v["s3_endpoint"].as_str());
        cfg.s3_bucket = non_empty_str(v["s3_bucket"].as_str());
        if let Some(r) = non_empty_str(v["s3_region"].as_str()) {
            cfg.s3_region = r;
        }
        if let Some(p) = v["s3_prefix"].as_str() {
            cfg.s3_prefix = p.trim().trim_matches('/').to_string();
        }
        if let Some(ps) = v["s3_path_style"].as_bool() {
            cfg.s3_path_style = ps;
        }
        cfg
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupConfig {
    pub enabled: bool,
    pub interval_hours: u64,
    pub retention_count: usize,
    /// Empty string means default `$ERGON_DATA_DIR/backups`.
    pub local_dir: String,
    pub offsite: BackupOffsiteConfig,
}

/// Daily backups are on unless an admin turns them off: a fresh company box backs itself up within a minute.
impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            interval_hours: DEFAULT_INTERVAL_HOURS,
            retention_count: DEFAULT_RETENTION_COUNT,
            local_dir: String::new(),
            offsite: BackupOffsiteConfig::default(),
        }
    }
}

impl BackupConfig {
    pub fn effective_local_dir(&self, data_dir: &Path) -> PathBuf {
        let trimmed = self.local_dir.trim();
        if trimmed.is_empty() {
            data_dir.join("backups")
        } else {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() {
                p
            } else {
                data_dir.join(p)
            }
        }
    }

    pub fn to_json(&self, data_dir: &Path) -> Value {
        json!({
            "enabled": self.enabled,
            "interval_hours": self.interval_hours,
            "retention_count": self.retention_count,
            "local_dir": self.local_dir,
            "effective_local_dir": self.effective_local_dir(data_dir).to_string_lossy(),
            "offsite": self.offsite.to_json(),
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.interval_hours == 0 || self.interval_hours > 8_760 {
            return Err("interval_hours must be between 1 and 8760".to_string());
        }
        if self.retention_count == 0 || self.retention_count > 1_000 {
            return Err("retention_count must be between 1 and 1000".to_string());
        }
        match self.offsite.kind.as_str() {
            "none" => Ok(()),
            "folder" => {
                if self
                    .offsite
                    .folder_path
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("")
                    .is_empty()
                {
                    return Err("offsite folder target requires a non-empty folder_path".to_string());
                }
                Ok(())
            }
            "s3" => {
                let bucket = self
                    .offsite
                    .s3_bucket
                    .as_deref()
                    .map(str::trim)
                    .unwrap_or("");
                if bucket.is_empty() || bucket.contains('/') || bucket.contains("..") {
                    return Err("offsite S3 target requires a valid s3_bucket name".to_string());
                }
                if let Some(ep) = self.offsite.s3_endpoint.as_deref() {
                    let trimmed = ep.trim();
                    if !trimmed.is_empty()
                        && !trimmed.starts_with("http://")
                        && !trimmed.starts_with("https://")
                    {
                        return Err(
                            "offsite S3 endpoint must start with http:// or https://".to_string()
                        );
                    }
                    if let Some(rest) = trimmed.strip_prefix("http://") {
                        // Plain HTTP would send backups and signed requests in the clear;
                        // only allow it for a local test endpoint.
                        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
                        let host = if authority.starts_with('[') {
                            authority.split(']').next().unwrap_or("").trim_start_matches('[')
                        } else {
                            authority.rsplit_once(':').map(|(h, _)| h).unwrap_or(authority)
                        };
                        let loopback = host.eq_ignore_ascii_case("localhost")
                            || host
                                .parse::<std::net::IpAddr>()
                                .map(|ip| ip.is_loopback())
                                .unwrap_or(false);
                        if authority.contains('@') || !loopback {
                            return Err(
                                "offsite S3 endpoint must use https:// (http:// is only allowed for localhost)"
                                    .to_string(),
                            );
                        }
                    }
                }
                if self.offsite.s3_region.trim().is_empty() {
                    return Err("offsite S3 target requires a non-empty s3_region".to_string());
                }
                Ok(())
            }
            other => Err(format!(
                "offsite kind must be 'none', 'folder', or 's3' (got '{other}')"
            )),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BackupRuntimeState {
    pub last_run_ms: Option<u64>,
    pub last_backup_name: Option<String>,
    pub last_backup_sha256: Option<String>,
    pub last_file_count: Option<usize>,
    pub last_zip_bytes: Option<u64>,
    pub last_offsite_status: Option<String>,
    pub last_error: Option<String>,
}

impl BackupRuntimeState {
    pub fn to_json(&self) -> Value {
        json!({
            "last_run_ms": self.last_run_ms,
            "last_backup_name": self.last_backup_name,
            "last_backup_sha256": self.last_backup_sha256,
            "last_file_count": self.last_file_count,
            "last_zip_bytes": self.last_zip_bytes,
            "last_offsite_status": self.last_offsite_status,
            "last_error": self.last_error,
        })
    }
}

#[derive(Clone, Debug)]
pub struct S3Credentials {
    pub access_key: String,
    pub secret_key: String,
    pub session_token: Option<String>,
}

pub fn s3_credentials_from_env() -> Option<S3Credentials> {
    let access_key = std::env::var("ERGON_BACKUP_S3_ACCESS_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let secret_key = std::env::var("ERGON_BACKUP_S3_SECRET_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    let session_token = std::env::var("ERGON_BACKUP_S3_SESSION_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(S3Credentials {
        access_key,
        secret_key,
        session_token,
    })
}

fn non_empty_str(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn env_bool(name: &str) -> Option<bool> {
    let raw = std::env::var(name).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn load_backup_config(data_dir: &Path) -> BackupConfig {
    let mut cfg = BackupConfig::default();
    let path = data_dir.join(BACKUP_CONFIG_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(en) = v["enabled"].as_bool() {
                cfg.enabled = en;
            }
            if let Some(h) = v["interval_hours"].as_u64().filter(|&n| n >= 1) {
                cfg.interval_hours = h.min(8_760);
            }
            if let Some(r) = v["retention_count"].as_u64().filter(|&n| n >= 1) {
                cfg.retention_count = (r as usize).min(1_000);
            }
            if let Some(d) = v["local_dir"].as_str() {
                cfg.local_dir = d.trim().to_string();
            }
            if v.get("offsite").is_some_and(Value::is_object) {
                cfg.offsite = BackupOffsiteConfig::from_json(&v["offsite"]);
            }
        }
    }

    // Apply environment overrides (credentials always come exclusively from env).
    if let Some(en) = env_bool("ERGON_BACKUP_ENABLED") {
        cfg.enabled = en;
    }
    if let Ok(h) = std::env::var("ERGON_BACKUP_INTERVAL_HOURS") {
        if let Ok(n) = h.trim().parse::<u64>() {
            if n >= 1 {
                cfg.interval_hours = n.min(8_760);
            }
        }
    }
    if let Ok(r) = std::env::var("ERGON_BACKUP_RETENTION_COUNT") {
        if let Ok(n) = r.trim().parse::<usize>() {
            if n >= 1 {
                cfg.retention_count = n.min(1_000);
            }
        }
    }
    if let Ok(d) = std::env::var("ERGON_BACKUP_LOCAL_DIR") {
        let trimmed = d.trim();
        if !trimmed.is_empty() {
            cfg.local_dir = trimmed.to_string();
        }
    }
    if let Ok(kind) = std::env::var("ERGON_BACKUP_OFFSITE_KIND") {
        let low = kind.trim().to_ascii_lowercase();
        if matches!(low.as_str(), "none" | "folder" | "s3") {
            cfg.offsite.kind = low;
        }
    }
    if let Ok(folder) = std::env::var("ERGON_BACKUP_OFFSITE_FOLDER") {
        let trimmed = folder.trim();
        if !trimmed.is_empty() {
            cfg.offsite.folder_path = Some(trimmed.to_string());
            if cfg.offsite.kind == "none" {
                cfg.offsite.kind = "folder".to_string();
            }
        }
    }
    if let Ok(ep) = std::env::var("ERGON_BACKUP_S3_ENDPOINT") {
        let trimmed = ep.trim();
        if !trimmed.is_empty() {
            cfg.offsite.s3_endpoint = Some(trimmed.to_string());
        }
    }
    if let Ok(b) = std::env::var("ERGON_BACKUP_S3_BUCKET") {
        let trimmed = b.trim();
        if !trimmed.is_empty() {
            cfg.offsite.s3_bucket = Some(trimmed.to_string());
            if cfg.offsite.kind == "none" {
                cfg.offsite.kind = "s3".to_string();
            }
        }
    }
    if let Ok(reg) = std::env::var("ERGON_BACKUP_S3_REGION") {
        let trimmed = reg.trim();
        if !trimmed.is_empty() {
            cfg.offsite.s3_region = trimmed.to_string();
        }
    }
    if let Ok(pfx) = std::env::var("ERGON_BACKUP_S3_PREFIX") {
        cfg.offsite.s3_prefix = pfx.trim().trim_matches('/').to_string();
    }
    if let Some(ps) = env_bool("ERGON_BACKUP_S3_PATH_STYLE") {
        cfg.offsite.s3_path_style = ps;
    }

    cfg
}

pub fn save_backup_config(data_dir: &Path, cfg: &BackupConfig) -> Result<(), String> {
    cfg.validate()?;
    let body = serde_json::to_vec_pretty(&json!({
        "enabled": cfg.enabled,
        "interval_hours": cfg.interval_hours,
        "retention_count": cfg.retention_count,
        "local_dir": cfg.local_dir,
        "offsite": {
            "kind": cfg.offsite.kind,
            "folder_path": cfg.offsite.folder_path.as_deref().unwrap_or(""),
            "s3_endpoint": cfg.offsite.s3_endpoint.as_deref().unwrap_or(""),
            "s3_bucket": cfg.offsite.s3_bucket.as_deref().unwrap_or(""),
            "s3_region": cfg.offsite.s3_region,
            "s3_prefix": cfg.offsite.s3_prefix,
            "s3_path_style": cfg.offsite.s3_path_style,
        },
    }))
    .map_err(|e| format!("serialize backup config: {e}"))?;
    atomic_write_bytes(&data_dir.join(BACKUP_CONFIG_FILE), &body)
        .map_err(|e| format!("save backup config: {e}"))
}

pub fn update_backup_config_from_json(
    data_dir: &Path,
    patch: &Value,
) -> Result<BackupConfig, String> {
    let mut cfg = load_backup_config(data_dir);
    if let Some(en) = patch["enabled"].as_bool() {
        cfg.enabled = en;
    }
    if let Some(h) = patch["interval_hours"].as_u64() {
        cfg.interval_hours = h;
    }
    if let Some(r) = patch["retention_count"].as_u64() {
        cfg.retention_count = r as usize;
    }
    if let Some(d) = patch["local_dir"].as_str() {
        cfg.local_dir = d.trim().to_string();
    }
    if let Some(off) = patch.get("offsite").filter(|v| v.is_object()) {
        if let Some(k) = off["kind"].as_str() {
            cfg.offsite.kind = k.trim().to_ascii_lowercase();
        }
        if off.get("folder_path").is_some() {
            cfg.offsite.folder_path = non_empty_str(off["folder_path"].as_str());
        }
        if off.get("s3_endpoint").is_some() {
            cfg.offsite.s3_endpoint = non_empty_str(off["s3_endpoint"].as_str());
        }
        if off.get("s3_bucket").is_some() {
            cfg.offsite.s3_bucket = non_empty_str(off["s3_bucket"].as_str());
        }
        if let Some(reg) = non_empty_str(off["s3_region"].as_str()) {
            cfg.offsite.s3_region = reg;
        }
        if let Some(pfx) = off["s3_prefix"].as_str() {
            cfg.offsite.s3_prefix = pfx.trim().trim_matches('/').to_string();
        }
        if let Some(ps) = off["s3_path_style"].as_bool() {
            cfg.offsite.s3_path_style = ps;
        }
    }
    save_backup_config(data_dir, &cfg)?;
    Ok(cfg)
}

pub fn load_backup_state(data_dir: &Path) -> BackupRuntimeState {
    let mut st = BackupRuntimeState::default();
    let path = data_dir.join(BACKUP_STATE_FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return st;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return st;
    };
    st.last_run_ms = v["last_run_ms"].as_u64();
    st.last_backup_name = non_empty_str(v["last_backup_name"].as_str());
    st.last_backup_sha256 = non_empty_str(v["last_backup_sha256"].as_str());
    st.last_file_count = v["last_file_count"].as_u64().map(|n| n as usize);
    st.last_zip_bytes = v["last_zip_bytes"].as_u64();
    st.last_offsite_status = non_empty_str(v["last_offsite_status"].as_str());
    st.last_error = non_empty_str(v["last_error"].as_str());
    st
}

pub fn save_backup_state(data_dir: &Path, st: &BackupRuntimeState) {
    if let Ok(body) = serde_json::to_vec_pretty(&st.to_json()) {
        let _ = atomic_write_bytes(&data_dir.join(BACKUP_STATE_FILE), &body);
    }
}

pub fn is_scheduled_backup_due(
    cfg: &BackupConfig,
    st: &BackupRuntimeState,
    now_ms: u64,
) -> bool {
    if !cfg.enabled {
        return false;
    }
    let interval_ms = std::env::var("ERGON_BACKUP_INTERVAL_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&s| s >= 1)
        .map(|s| s.saturating_mul(1_000))
        .unwrap_or_else(|| cfg.interval_hours.max(1).saturating_mul(3_600_000));
    match st.last_run_ms {
        None => true,
        Some(last) => now_ms.saturating_sub(last) >= interval_ms,
    }
}

// ---------------------------------------------------------------------------
// Timestamps & Path Safety
// ---------------------------------------------------------------------------

fn format_utc_iso(ms: u64) -> String {
    let (y, m, d) = records::civil_from_millis(ms);
    let secs_in_day = (ms / 1_000) % 86_400;
    let hh = secs_in_day / 3_600;
    let mm = (secs_in_day % 3_600) / 60;
    let ss = secs_in_day % 60;
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

fn format_archive_stamp(ms: u64) -> String {
    let (y, m, d) = records::civil_from_millis(ms);
    let secs_in_day = (ms / 1_000) % 86_400;
    let hh = secs_in_day / 3_600;
    let mm = (secs_in_day % 3_600) / 60;
    let ss = secs_in_day % 60;
    let millis = ms % 1_000;
    format!("{y:04}{m:02}{d:02}-{hh:02}{mm:02}{ss:02}-{millis:03}Z")
}

fn dos_datetime_from_ms(ms: u64) -> (u16, u16) {
    let (y, m, d) = records::civil_from_millis(ms);
    let secs_in_day = (ms / 1_000) % 86_400;
    let hh = (secs_in_day / 3_600) as u16;
    let mm = ((secs_in_day % 3_600) / 60) as u16;
    let ss2 = ((secs_in_day % 60) / 2) as u16;
    let clamped_y = y.clamp(1980, 2107) as u16;
    let dos_time = (hh << 11) | (mm << 5) | ss2;
    let dos_date = ((clamped_y - 1980) << 9) | ((m as u16) << 5) | (d as u16);
    (dos_time, dos_date)
}

/// Strictly validates a relative path inside a backup archive or manifest.
/// Rejects empty paths, leading slashes, backslashes, Windows drive prefixes,
/// NUL/control characters, `.` and `..` segments, and trailing slashes.
pub fn validate_safe_rel_path(raw: &str) -> Result<(), String> {
    if raw.is_empty() {
        return Err("empty path in backup archive".to_string());
    }
    if raw.bytes().any(|b| b == 0 || b < 0x20) {
        return Err(format!("control or NUL byte in archive path '{raw}'"));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.ends_with('/') || raw.ends_with('\\') {
        return Err(format!("unsafe leading or trailing separator in archive path '{raw}'"));
    }
    if raw.contains('\\') {
        return Err(format!("backslash traversal sequence in archive path '{raw}'"));
    }
    let bytes = raw.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Err(format!("Windows drive prefix in archive path '{raw}'"));
    }
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("path traversal segment in archive path '{raw}'"));
        }
    }
    for comp in Path::new(raw).components() {
        match comp {
            Component::Normal(_) => {}
            _ => return Err(format!("unsafe path component in archive path '{raw}'")),
        }
    }
    Ok(())
}

/// Strictly validates a single backup archive filename (used for API download & restore).
pub fn validate_backup_filename(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 160 {
        return Err("invalid backup filename".to_string());
    }
    if name.starts_with('.') || name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err("backup filename contains unsafe path characters".to_string());
    }
    if !name.ends_with(".zip") {
        return Err("backup filename must end with .zip".to_string());
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("backup filename contains disallowed characters".to_string());
    }
    Ok(())
}

/// Resolves a backup filename strictly inside `backup_dir` (rejects traversal & symlinks).
pub fn resolve_confined_backup_path(backup_dir: &Path, name: &str) -> Result<PathBuf, String> {
    validate_backup_filename(name)?;
    let canonical_root = std::fs::canonicalize(backup_dir)
        .map_err(|_| "backup directory does not exist".to_string())?;
    let resolved = sandbox_path_resolving(&canonical_root, name, true)?;
    let meta = std::fs::symlink_metadata(&resolved)
        .map_err(|_| format!("backup archive '{name}' not found"))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(format!("backup archive '{name}' is not a regular file"));
    }
    if resolved.parent() != Some(canonical_root.as_path()) {
        return Err("backup archive escapes backup directory".to_string());
    }
    Ok(resolved)
}

// ---------------------------------------------------------------------------
// Hardened Backup ZIP Writer & Reader (DEFLATE + CRC-32 + Symlink Rejection)
//
// Both sides stream: the writer appends each entry to a `Write` sink and keeps
// only the central directory in memory; the reader seeks around a `Read + Seek`
// source and holds one member at a time. ZIP64 is used only when an offset,
// size or entry count no longer fits the classic 32/16-bit fields, so small
// archives stay byte-compatible with the pre-streaming format.
// ---------------------------------------------------------------------------

const ZIP64_LIMIT: u64 = 0xFFFF_FFFF;

struct BackupZipEntry {
    name: String,
    method: u16,
    crc32: u32,
    comp_size: u64,
    uncomp_size: u64,
    local_offset: u64,
    version_made_by: u16,
    external_attrs: u32,
    dos_datetime: u32,
}

impl BackupZipEntry {
    fn unix_mode(&self) -> u32 {
        (self.external_attrs >> 16) & 0o170000
    }

    fn is_symlink_or_special(&self) -> bool {
        let file_type = self.unix_mode();
        let unix_host = (self.version_made_by >> 8) == 3;
        if file_type == 0o120000 {
            return true;
        }
        if unix_host && file_type != 0 && file_type != 0o100000 && file_type != 0o040000 {
            return true;
        }
        false
    }
}

fn entry_cap(name: &str) -> usize {
    if name == BACKUP_MANIFEST_NAME { MAX_MANIFEST_BYTES } else { MAX_BACKUP_ENTRY_BYTES }
}

/// Entry holding piece `i` (the first piece is the file's own entry, so `i` starts at 1) of a file cut in pieces.
fn chunk_entry_name(rel: &str, i: u32) -> String {
    format!("chunks/{rel}/{i:06}")
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn le64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Streaming ZIP writer: entries go straight to `out`; only the central
/// directory (~100 bytes per entry) is buffered until `finish`.
struct BackupZipWriter<W: Write> {
    out: W,
    pos: u64,
    central: Vec<u8>,
    count: u64,
    dos_time: u16,
    dos_date: u16,
    /// Offsets/sizes/counts at or above this switch to ZIP64 records.
    /// Always `ZIP64_LIMIT` outside unit tests.
    zip64_from: u64,
}

impl<W: Write> BackupZipWriter<W> {
    fn new(out: W, created_at_ms: u64) -> Self {
        let (dos_time, dos_date) = dos_datetime_from_ms(created_at_ms);
        Self {
            out,
            pos: 0,
            central: Vec::new(),
            count: 0,
            dos_time,
            dos_date,
            zip64_from: ZIP64_LIMIT,
        }
    }

    fn put(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.out
            .write_all(bytes)
            .map_err(|e| format!("write backup archive: {e}"))?;
        self.pos += bytes.len() as u64;
        Ok(())
    }

    fn add(&mut self, name: &str, data: &[u8]) -> Result<(), String> {
        if self.count >= MAX_BACKUP_ENTRIES as u64 {
            return Err(format!(
                "instance has more than {MAX_BACKUP_ENTRIES} files; backup archive entry limit reached"
            ));
        }
        if data.len() > entry_cap(name) {
            return Err(format!("backup entry '{name}' is too large"));
        }
        let nb = name.as_bytes();
        if nb.len() > u16::MAX as usize {
            return Err(format!("entry name too long: '{name}'"));
        }
        let crc = crc32(data);
        let deflated = miniz_oxide::deflate::compress_to_vec(data, 6);
        let (method, body): (u16, &[u8]) = if deflated.len() < data.len() {
            (8, &deflated)
        } else {
            (0, data)
        };
        // Entries are capped well below 4 GiB, so only the offset can need ZIP64.
        let offset = self.pos;
        let zip64 = offset >= self.zip64_from;
        let version_needed: u16 = if zip64 { 45 } else { 20 };
        let (dos_time, dos_date) = (self.dos_time, self.dos_date);

        let mut lh = Vec::with_capacity(30 + nb.len());
        lh.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        lh.extend_from_slice(&20u16.to_le_bytes());
        lh.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8
        lh.extend_from_slice(&method.to_le_bytes());
        lh.extend_from_slice(&dos_time.to_le_bytes());
        lh.extend_from_slice(&dos_date.to_le_bytes());
        lh.extend_from_slice(&crc.to_le_bytes());
        lh.extend_from_slice(&(body.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(data.len() as u32).to_le_bytes());
        lh.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        lh.extend_from_slice(&0u16.to_le_bytes()); // extra len
        lh.extend_from_slice(nb);
        self.put(&lh)?;
        self.put(body)?;

        let c = &mut self.central;
        c.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        c.extend_from_slice(&((3u16 << 8) | version_needed).to_le_bytes()); // Unix host
        c.extend_from_slice(&version_needed.to_le_bytes());
        c.extend_from_slice(&0x0800u16.to_le_bytes());
        c.extend_from_slice(&method.to_le_bytes());
        c.extend_from_slice(&dos_time.to_le_bytes());
        c.extend_from_slice(&dos_date.to_le_bytes());
        c.extend_from_slice(&crc.to_le_bytes());
        c.extend_from_slice(&(body.len() as u32).to_le_bytes());
        c.extend_from_slice(&(data.len() as u32).to_le_bytes());
        c.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        c.extend_from_slice(&(if zip64 { 12u16 } else { 0 }).to_le_bytes()); // extra len
        c.extend_from_slice(&[0u8; 6]); // comment len, disk, internal attrs
        c.extend_from_slice(&(0o100644u32 << 16).to_le_bytes());
        let off32 = if zip64 { u32::MAX } else { offset as u32 };
        c.extend_from_slice(&off32.to_le_bytes());
        c.extend_from_slice(nb);
        if zip64 {
            c.extend_from_slice(&1u16.to_le_bytes()); // ZIP64 extended information
            c.extend_from_slice(&8u16.to_le_bytes());
            c.extend_from_slice(&offset.to_le_bytes());
        }
        self.count += 1;
        Ok(())
    }

    /// Streams a file in, `chunk` bytes per entry: the first piece at `name`, the rest at
    /// `chunks/<rel>/000001`, `000002`... Returns the file's size and SHA-256 over all pieces.
    fn add_file(&mut self, name: &str, rel: &str, mut src: impl Read, chunk: usize) -> Result<(u64, String), String> {
        let (mut sha, mut size, mut buf) = (Sha256::new(), 0u64, Vec::new());
        for i in 0u32.. {
            buf.clear();
            (&mut src)
                .take(chunk as u64)
                .read_to_end(&mut buf)
                .map_err(|e| format!("read '{rel}': {e}"))?;
            if i > 0 && buf.is_empty() {
                break;
            }
            sha.update(&buf);
            size += buf.len() as u64;
            self.add(&if i == 0 { name.to_string() } else { chunk_entry_name(rel, i) }, &buf)?;
            if buf.len() < chunk {
                break;
            }
        }
        Ok((size, hex_lower(&sha.finalize())))
    }

    fn finish(mut self) -> Result<W, String> {
        let cd_off = self.pos;
        let cd_len = self.central.len() as u64;
        let central = std::mem::take(&mut self.central);
        self.put(&central)?;
        let zip64 = self.count >= self.zip64_from.min(0xFFFF)
            || cd_off >= self.zip64_from
            || cd_len >= self.zip64_from;
        let mut tail = Vec::with_capacity(98);
        if zip64 {
            let rec_off = self.pos;
            tail.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
            tail.extend_from_slice(&44u64.to_le_bytes()); // remaining record size
            tail.extend_from_slice(&((3u16 << 8) | 45).to_le_bytes());
            tail.extend_from_slice(&45u16.to_le_bytes());
            tail.extend_from_slice(&[0u8; 8]); // disk numbers
            tail.extend_from_slice(&self.count.to_le_bytes());
            tail.extend_from_slice(&self.count.to_le_bytes());
            tail.extend_from_slice(&cd_len.to_le_bytes());
            tail.extend_from_slice(&cd_off.to_le_bytes());
            tail.extend_from_slice(&0x0706_4b50u32.to_le_bytes()); // locator
            tail.extend_from_slice(&0u32.to_le_bytes());
            tail.extend_from_slice(&rec_off.to_le_bytes());
            tail.extend_from_slice(&1u32.to_le_bytes());
        }
        let n16 = if zip64 { u16::MAX } else { self.count as u16 };
        let clamp = |v: u64| if zip64 { u32::MAX } else { v as u32 };
        tail.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        tail.extend_from_slice(&[0u8; 4]); // disk numbers
        tail.extend_from_slice(&n16.to_le_bytes());
        tail.extend_from_slice(&n16.to_le_bytes());
        tail.extend_from_slice(&clamp(cd_len).to_le_bytes());
        tail.extend_from_slice(&clamp(cd_off).to_le_bytes());
        tail.extend_from_slice(&0u16.to_le_bytes());
        self.put(&tail)?;
        Ok(self.out)
    }
}

struct BackupZipReader<R: Read + Seek> {
    src: std::cell::RefCell<R>,
    entries: Vec<BackupZipEntry>,
    by_name: BTreeMap<String, usize>,
    inflated: std::cell::Cell<u64>,
}

fn read_at<R: Read + Seek>(r: &mut R, at: u64, len: usize) -> Result<Vec<u8>, String> {
    r.seek(SeekFrom::Start(at)).map_err(|e| format!("seek backup archive: {e}"))?;
    let mut buf = Vec::new();
    r.take(len as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read backup archive: {e}"))?;
    if buf.len() != len {
        return Err("truncated ZIP archive".to_string());
    }
    Ok(buf)
}

impl<R: Read + Seek> BackupZipReader<R> {
    fn open(mut src: R) -> Result<Self, String> {
        let len = src
            .seek(SeekFrom::End(0))
            .map_err(|e| format!("seek backup archive: {e}"))?;
        if len < 22 {
            return Err("not a valid ZIP archive (file too short)".to_string());
        }
        let tail_len = len.min(22 + 65_535);
        let tail_start = len - tail_len;
        let tail = read_at(&mut src, tail_start, tail_len as usize)?;
        let eocd = (0..=tail.len() - 22)
            .rev()
            .find(|&i| le32(&tail, i) == Some(0x0605_4b50))
            .ok_or_else(|| "not a valid ZIP archive (missing central directory)".to_string())?;
        let mut count = le16(&tail, eocd + 10).ok_or("corrupt ZIP end-of-central-directory")? as u64;
        let mut cd_size = le32(&tail, eocd + 12).ok_or("corrupt ZIP central directory size")? as u64;
        let mut cd_off = le32(&tail, eocd + 16).ok_or("corrupt ZIP central directory offset")? as u64;
        let mut cd_limit = tail_start + eocd as u64;
        if count == 0xFFFF || cd_size == ZIP64_LIMIT || cd_off == ZIP64_LIMIT {
            let loc_at = cd_limit
                .checked_sub(20)
                .ok_or("corrupt ZIP64 end-of-central-directory locator")?;
            let loc = read_at(&mut src, loc_at, 20)?;
            if le32(&loc, 0) != Some(0x0706_4b50) {
                return Err("corrupt ZIP64 end-of-central-directory locator".to_string());
            }
            let rec_at = le64(&loc, 8).ok_or("corrupt ZIP64 locator")?;
            if rec_at.checked_add(56).is_none_or(|end| end > loc_at) {
                return Err("corrupt ZIP64 end-of-central-directory offset".to_string());
            }
            let rec = read_at(&mut src, rec_at, 56)?;
            if le32(&rec, 0) != Some(0x0606_4b50) {
                return Err("corrupt ZIP64 end-of-central-directory record".to_string());
            }
            count = le64(&rec, 32).ok_or("corrupt ZIP64 record")?;
            cd_size = le64(&rec, 40).ok_or("corrupt ZIP64 record")?;
            cd_off = le64(&rec, 48).ok_or("corrupt ZIP64 record")?;
            cd_limit = rec_at;
        }
        if count > MAX_BACKUP_ENTRIES as u64 {
            return Err(format!("ZIP archive exceeds maximum entry count ({MAX_BACKUP_ENTRIES})"));
        }
        let cd_end = cd_off
            .checked_add(cd_size)
            .ok_or("corrupt ZIP central directory bounds")?;
        if cd_end > cd_limit {
            return Err("corrupt ZIP central directory extends past EOCD".to_string());
        }
        let cd = read_at(&mut src, cd_off, cd_size as usize)?;

        let count = count as usize;
        let mut entries = Vec::with_capacity(count);
        let mut by_name = BTreeMap::new();
        let mut p = 0usize;
        for _ in 0..count {
            if le32(&cd, p) != Some(0x0201_4b50) {
                return Err("corrupt ZIP central directory header".to_string());
            }
            let version_made_by = le16(&cd, p + 4).ok_or("corrupt ZIP entry")?;
            let method = le16(&cd, p + 10).ok_or("corrupt ZIP entry")?;
            let crc = le32(&cd, p + 16).ok_or("corrupt ZIP entry")?;
            let mut comp_size = le32(&cd, p + 20).ok_or("corrupt ZIP entry")? as u64;
            let mut uncomp_size = le32(&cd, p + 24).ok_or("corrupt ZIP entry")? as u64;
            let n = le16(&cd, p + 28).ok_or("corrupt ZIP entry")? as usize;
            let e = le16(&cd, p + 30).ok_or("corrupt ZIP entry")? as usize;
            let c = le16(&cd, p + 32).ok_or("corrupt ZIP entry")? as usize;
            let external_attrs = le32(&cd, p + 38).ok_or("corrupt ZIP entry")?;
            let dos_datetime = le32(&cd, p + 12).ok_or("corrupt ZIP entry")?;
            let mut local_offset = le32(&cd, p + 42).ok_or("corrupt ZIP entry")? as u64;
            let name_bytes = cd.get(p + 46..p + 46 + n).ok_or("truncated ZIP entry name")?;
            let name = std::str::from_utf8(name_bytes)
                .map_err(|_| "ZIP archive contains non-UTF-8 entry name".to_string())?
                .to_string();
            if uncomp_size == ZIP64_LIMIT || comp_size == ZIP64_LIMIT || local_offset == ZIP64_LIMIT {
                // ZIP64 extended information: only the saturated fields, in this order.
                let extra = cd.get(p + 46 + n..p + 46 + n + e).ok_or("truncated ZIP extra field")?;
                let mut x = 0usize;
                let mut found = false;
                while x + 4 <= extra.len() {
                    let tag = le16(extra, x).ok_or("corrupt ZIP extra field")?;
                    let sz = le16(extra, x + 2).ok_or("corrupt ZIP extra field")? as usize;
                    if tag == 1 {
                        let mut q = x + 4;
                        for field in [&mut uncomp_size, &mut comp_size, &mut local_offset] {
                            if *field == ZIP64_LIMIT {
                                *field = le64(extra, q).ok_or("corrupt ZIP64 extra field")?;
                                q += 8;
                            }
                        }
                        found = true;
                        break;
                    }
                    x += 4 + sz;
                }
                if !found {
                    return Err(format!("ZIP entry '{name}' is missing its ZIP64 extra field"));
                }
            }
            if by_name.insert(name.clone(), entries.len()).is_some() {
                return Err(format!("ZIP archive contains duplicate entry '{name}'"));
            }
            entries.push(BackupZipEntry {
                name,
                method,
                crc32: crc,
                comp_size,
                uncomp_size,
                local_offset,
                version_made_by,
                external_attrs,
                dos_datetime,
            });
            p = p
                .checked_add(46 + n + e + c)
                .ok_or("corrupt ZIP directory pointer")?;
        }
        Ok(Self {
            src: std::cell::RefCell::new(src),
            entries,
            by_name,
            inflated: std::cell::Cell::new(0),
        })
    }

    fn read_entry(&self, entry: &BackupZipEntry) -> Result<Vec<u8>, String> {
        let cap = entry_cap(&entry.name);
        if entry.uncomp_size > cap as u64 {
            return Err(format!("archive member '{}' exceeds size limit", entry.name));
        }
        // Stored members are never larger than the cap; deflate adds ~5 bytes per 64 KiB.
        if entry.comp_size > (cap + cap / 1024) as u64 {
            return Err(format!("archive member '{}' exceeds size limit", entry.name));
        }
        let mut src = self.src.borrow_mut();
        let lh = entry.local_offset;
        let head = read_at(&mut *src, lh, 30)
            .map_err(|_| format!("corrupt local header for '{}'", entry.name))?;
        if le32(&head, 0) != Some(0x0403_4b50) {
            return Err(format!("corrupt local header for '{}'", entry.name));
        }
        // The local header must agree with the central directory (unless sizes
        // are deferred to a data descriptor, which our writer never does).
        let flags = le16(&head, 6).unwrap_or(0);
        let lsize = |at| le32(&head, at).map(u64::from);
        let size_ok = |v: Option<u64>, want: u64| v == Some(want) || v == Some(ZIP64_LIMIT);
        if flags & 8 == 0
            && (le16(&head, 8) != Some(entry.method)
                || le32(&head, 10) != Some(entry.dos_datetime)
                || le32(&head, 14) != Some(entry.crc32)
                || !size_ok(lsize(18), entry.comp_size)
                || !size_ok(lsize(22), entry.uncomp_size))
        {
            return Err(format!("local header mismatch for '{}'", entry.name));
        }
        let lh_name_len = le16(&head, 26).ok_or("corrupt local header")? as usize;
        let lh_extra_len = le16(&head, 28).ok_or("corrupt local header")? as u64;
        let lh_name_bytes = read_at(&mut *src, lh + 30, lh_name_len)
            .map_err(|_| format!("truncated local name for '{}'", entry.name))?;
        if lh_name_bytes != entry.name.as_bytes() {
            return Err(format!(
                "local header filename mismatch for '{}'",
                entry.name
            ));
        }
        let start = lh + 30 + lh_name_len as u64 + lh_extra_len;
        let raw = read_at(&mut *src, start, entry.comp_size as usize)
            .map_err(|_| format!("truncated payload for '{}'", entry.name))?;
        drop(src);

        let budget = MAX_BACKUP_TOTAL_BYTES.saturating_sub(self.inflated.get());
        if budget == 0 {
            return Err("backup archive exceeds total expansion cap".to_string());
        }
        let limit = (cap as u64).min(budget) as usize;
        let out = match entry.method {
            0 => {
                if raw.len() > limit {
                    return Err(format!("archive member '{}' exceeds expansion cap", entry.name));
                }
                raw
            }
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&raw, limit)
                .map_err(|_| format!("archive member '{}' is corrupted or exceeds size limit", entry.name))?,
            m => {
                return Err(format!(
                    "archive member '{}' uses unsupported compression method {m}",
                    entry.name
                ));
            }
        };
        if out.len() as u64 != entry.uncomp_size {
            return Err(format!(
                "archive member '{}' size mismatch (declared {}, actual {})",
                entry.name,
                entry.uncomp_size,
                out.len()
            ));
        }
        let actual_crc = crc32(&out);
        if actual_crc != entry.crc32 {
            return Err(format!(
                "archive member '{}' CRC-32 mismatch (corrupted data)",
                entry.name
            ));
        }
        self.inflated.set(self.inflated.get() + out.len() as u64);
        Ok(out)
    }

    /// Entry names holding the file stored at `archive_path`: that entry, then any `chunks/<rel>/` pieces in order.
    fn pieces(&self, archive_path: &str, rel: &str) -> Vec<String> {
        let mut names = vec![archive_path.to_string()];
        loop {
            let next = chunk_entry_name(rel, names.len() as u32);
            if !self.by_name.contains_key(&next) {
                return names;
            }
            names.push(next);
        }
    }

    /// Streams a file's pieces, in order and one at a time, to `sink`. Returns the file's size and SHA-256.
    fn read_file(&self, archive_path: &str, rel: &str, mut sink: impl FnMut(&[u8]) -> Result<(), String>) -> Result<(u64, String), String> {
        let (mut sha, mut size) = (Sha256::new(), 0u64);
        for name in self.pieces(archive_path, rel) {
            let &idx = self.by_name.get(&name).ok_or_else(|| format!("'{name}' is missing from ZIP"))?;
            let data = self.read_entry(&self.entries[idx])?;
            sha.update(&data);
            size += data.len() as u64;
            sink(&data)?;
        }
        Ok((size, hex_lower(&sha.finalize())))
    }
}

// ---------------------------------------------------------------------------
// Manifest Format & Canonical Digest
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BackupManifestFile {
    pub path: String,
    pub archive_path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Debug)]
pub struct BackupManifest {
    pub schema: String,
    pub ergon_version: String,
    pub created_at_utc: String,
    pub created_at_ms: u64,
    pub file_count: usize,
    pub total_bytes: u64,
    pub files: Vec<BackupManifestFile>,
    pub manifest_sha256: String,
}

impl BackupManifest {
    pub fn compute_digest(&self) -> String {
        use std::fmt::Write as _;
        let mut hasher = Sha256::new();
        hasher.update(self.schema.as_bytes());
        hasher.update(b"\nversion:");
        hasher.update(self.ergon_version.as_bytes());
        hasher.update(b"\ncreated_at_utc:");
        hasher.update(self.created_at_utc.as_bytes());
        hasher.update(b"\ncreated_at_ms:");
        hasher.update(self.created_at_ms.to_string().as_bytes());
        hasher.update(b"\nfile_count:");
        hasher.update(self.file_count.to_string().as_bytes());
        hasher.update(b"\ntotal_bytes:");
        hasher.update(self.total_bytes.to_string().as_bytes());
        hasher.update(b"\n");
        for f in &self.files {
            hasher.update(f.path.as_bytes());
            hasher.update(b"|");
            hasher.update(f.archive_path.as_bytes());
            hasher.update(b"|");
            hasher.update(f.size_bytes.to_string().as_bytes());
            hasher.update(b"|");
            hasher.update(f.sha256.as_bytes());
            hasher.update(b"\n");
        }
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            let _ = write!(&mut hex, "{b:02x}");
        }
        hex
    }

    pub fn to_json(&self) -> Value {
        json!({
            "schema": self.schema,
            "ergon_version": self.ergon_version,
            "created_at_utc": self.created_at_utc,
            "created_at_ms": self.created_at_ms,
            "file_count": self.file_count,
            "total_bytes": self.total_bytes,
            "files": self.files.iter().map(|f| json!({
                "path": f.path,
                "archive_path": f.archive_path,
                "size_bytes": f.size_bytes,
                "sha256": f.sha256,
            })).collect::<Vec<_>>(),
            "manifest_sha256": self.manifest_sha256,
        })
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let schema = v["schema"]
            .as_str()
            .ok_or("backup-manifest.json missing schema")?
            .to_string();
        let ergon_version = v["ergon_version"]
            .as_str()
            .ok_or("backup-manifest.json missing ergon_version")?
            .to_string();
        let created_at_utc = v["created_at_utc"]
            .as_str()
            .ok_or("backup-manifest.json missing created_at_utc")?
            .to_string();
        let created_at_ms = v["created_at_ms"]
            .as_u64()
            .ok_or("backup-manifest.json missing created_at_ms")?;
        let file_count = v["file_count"]
            .as_u64()
            .ok_or("backup-manifest.json missing file_count")? as usize;
        let total_bytes = v["total_bytes"]
            .as_u64()
            .ok_or("backup-manifest.json missing total_bytes")?;
        let manifest_sha256 = v["manifest_sha256"]
            .as_str()
            .ok_or("backup-manifest.json missing manifest_sha256")?
            .trim()
            .to_ascii_lowercase();
        let arr = v["files"]
            .as_array()
            .ok_or("backup-manifest.json missing files array")?;
        let mut files = Vec::with_capacity(arr.len());
        for item in arr {
            let path = item["path"]
                .as_str()
                .ok_or("manifest entry missing path")?
                .to_string();
            let archive_path = item["archive_path"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("data/{path}"));
            let size_bytes = item["size_bytes"]
                .as_u64()
                .ok_or("manifest entry missing size_bytes")?;
            let sha256 = item["sha256"]
                .as_str()
                .ok_or("manifest entry missing sha256")?
                .trim()
                .to_ascii_lowercase();
            files.push(BackupManifestFile {
                path,
                archive_path,
                size_bytes,
                sha256,
            });
        }
        Ok(Self {
            schema,
            ergon_version,
            created_at_utc,
            created_at_ms,
            file_count,
            total_bytes,
            files,
            manifest_sha256,
        })
    }
}

// ---------------------------------------------------------------------------
// Snapshot Collection & Archive Creation
// ---------------------------------------------------------------------------

fn is_transient_temp_or_lock(file_name: &str) -> bool {
    let low = file_name.to_ascii_lowercase();
    low.ends_with(".tmp")
        || low.ends_with(".lock")
        || low.ends_with(".part")
        || low.contains(".ergon-") && low.ends_with(".tmp")
        || low.starts_with(".ergon-restore-stage-")
        || low.starts_with(".ergon-pre-restore-")
        || low.starts_with("watch-restore-")
        || low == BACKUP_STATE_FILE
        || is_key_material(&low)
}

/// Top-level names a backup never holds and a restore must leave alone: the backups themselves, and the
/// downloads that can be fetched again (voice, the document reader, the memory model, the update trial copy).
/// `models` only ever holds the memory model. Keep in step with the left-out folders in
/// `collect_snapshot_files` and `build_backup_archive_in_pieces`.
fn left_in_place(name: &str) -> bool {
    matches!(name, "backups" | "voice" | "ocr" | "update-check" | "models") || is_transient_temp_or_lock(name)
}

/// Vault master keys, the first-run setup code, the Ed25519 identity private keys
/// (`hub_identity.json` / `node_identity.json`), the TLS private key and the TOTP
/// secrets (`auth_two_step.json`) never go into an archive: a backup must not carry
/// the keys that decrypt the secrets next to them, and backups may be uploaded
/// unencrypted. Callers pass a lower-cased basename, so `key.pem` also catches
/// `tls/key.pem`. Keep `ERGON_SECRET_KEY` (or the `.vault.key` file / OS keychain) separately.
fn is_key_material(low_name: &str) -> bool {
    low_name == ".vault.key"
        || low_name == ".vault.key.dpapi"
        || low_name == "setup-code.txt"
        || matches!(low_name, "hub_identity.json" | "node_identity.json" | "auth_two_step.json" | "key.pem")
}

fn canonical_or_normalized(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn should_exclude_path(path: &Path, excluded_roots: &[PathBuf]) -> bool {
    let norm = canonical_or_normalized(path);
    for ex in excluded_roots {
        if norm == *ex || norm.starts_with(ex) {
            return true;
        }
    }
    false
}

fn collect_snapshot_files(
    data_dir: &Path,
    excluded_roots: &[PathBuf],
) -> Result<Vec<(String, PathBuf)>, String> {
    fn walk(
        root: &Path,
        dir: &Path,
        excluded_roots: &[PathBuf],
        depth: usize,
        out: &mut Vec<(String, PathBuf)>,
    ) -> Result<(), String> {
        if depth > 24 {
            return Ok(());
        }
        let rd = std::fs::read_dir(dir)
            .map_err(|e| format!("read directory '{}': {e}", dir.display()))?;
        for entry in rd {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            if is_transient_temp_or_lock(&name) {
                continue;
            }
            let Ok(ft) = entry.file_type() else { continue };
            // Never follow or archive symlinks (prevents data_dir escapes).
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if should_exclude_path(&p, excluded_roots) {
                continue;
            }
            if ft.is_dir() {
                // "ocr" is the downloaded document-reading add-on: 4 GB that can be installed again.
                if depth == 0 && (name == "backups" || name == "ocr") {
                    continue;
                }
                walk(root, &p, excluded_roots, depth + 1, out)?;
            } else if ft.is_file() {
                let rel = p
                    .strip_prefix(root)
                    .map_err(|e| format!("strip prefix: {e}"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                validate_safe_rel_path(&rel)?;
                out.push((rel, p));
            }
        }
        Ok(())
    }

    let mut discovered = Vec::new();
    if data_dir.exists() {
        walk(data_dir, data_dir, excluded_roots, 0, &mut discovered)?;
    }
    discovered.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(discovered)
}

const TEMP_PREFIX: &str = ".ergon-tmp-";

/// In-progress archives are `.ergon-tmp-<pid>-<seq>-<final name>.part` beside
/// the final file: never listed, never pruned, renamed into place only once complete.
fn temp_path_for(dest: &Path) -> PathBuf {
    let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let name = dest.file_name().and_then(|s| s.to_str()).unwrap_or("backup.zip");
    dest.with_file_name(format!("{TEMP_PREFIX}{}-{seq}-{name}.part", std::process::id()))
}

/// Remove temp archives left behind by a crashed (kill -9, power loss) run:
/// ours (`.part`) and the pre-streaming `atomic_write_bytes` ones (`.tmp`).
fn cleanup_stale_backup_temps(dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let now = std::time::SystemTime::now();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let ours = (name.starts_with(TEMP_PREFIX) && name.ends_with(".part"))
            || ((name.starts_with(".ergon-backup-") || name.starts_with(".pre-restore-"))
                && name.ends_with(".tmp"));
        if !ours {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age.as_millis() as u64 >= STALE_TEMP_MS);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Deletes the temp file on drop unless disarmed (any error path).
struct TempGuard(Option<PathBuf>);
impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(ref p) = self.0 {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// fsync `tmp`'s data is the caller's job; this renames it over `dest` and
/// fsyncs the directory so the rename itself survives a crash.
fn commit_temp(guard: &mut TempGuard, dest: &Path) -> Result<(), String> {
    let tmp = guard.0.as_ref().ok_or("temp file already committed")?;
    std::fs::rename(tmp, dest).map_err(|e| format!("rename into '{}': {e}", dest.display()))?;
    guard.0 = None;
    #[cfg(unix)]
    if let Some(dir) = dest.parent().filter(|d| !d.as_os_str().is_empty()) {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn sha256_reader<R: Read>(mut r: R) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex_lower(&h.finalize()))
}

/// A backup's SHA-256: its `.sha256` sidecar when present, else hashed (streamed).
pub fn backup_sha256(zip_path: &Path) -> std::io::Result<String> {
    match read_sidecar_sha256(zip_path) {
        Some(h) => Ok(h),
        None => sha256_file(zip_path),
    }
}

/// SHA-256 of a file, streamed (never loads the file).
pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    sha256_reader(std::fs::File::open(path)?)
}

/// Stream-copy `src` to `dest` via a fsynced temp + rename.
/// Archives hold every person's data: only the owner may read them.
fn create_owner_only(path: &Path) -> std::io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    opts.open(path)
}

fn copy_file_atomic(src: &Path, dest: &Path) -> Result<(), String> {
    let mut guard = TempGuard(Some(temp_path_for(dest)));
    let tmp = guard.0.clone().unwrap_or_default();
    let mut from = std::fs::File::open(src).map_err(|e| format!("open '{}': {e}", src.display()))?;
    let mut to = create_owner_only(&tmp).map_err(|e| format!("create '{}': {e}", tmp.display()))?;
    std::io::copy(&mut from, &mut to)
        .and_then(|_| to.sync_all())
        .map_err(|e| format!("copy to '{}': {e}", tmp.display()))?;
    drop(to);
    commit_temp(&mut guard, dest)
}

#[derive(Clone, Debug)]
pub struct BuiltBackupArchive {
    pub zip_len: u64,
    pub sha256: String,
    pub manifest: BackupManifest,
}

/// Snapshot `data_dir` into a verified ZIP at `dest`.
///
/// Streams one file at a time into a temp file beside `dest` (memory stays at
/// one member plus the central directory, whatever the instance size), fsyncs,
/// re-verifies the temp file from disk, and only then renames it to `dest`.
/// A crash at any point leaves at most a `.part` temp, never a file that
/// looks like a finished backup; stale temps are swept on the next run.
pub fn build_backup_archive(
    data_dir: &Path,
    extra_excludes: &[PathBuf],
    dest: &Path,
) -> Result<BuiltBackupArchive, String> {
    build_backup_archive_in_pieces(data_dir, extra_excludes, dest, BACKUP_CHUNK_BYTES)
}

/// [`build_backup_archive`] with the piece size chosen, so tests can cut small files in pieces.
fn build_backup_archive_in_pieces(
    data_dir: &Path,
    extra_excludes: &[PathBuf],
    dest: &Path,
    chunk: usize,
) -> Result<BuiltBackupArchive, String> {
    let now_ms = records::now_millis();
    let created_at_utc = format_utc_iso(now_ms);

    // The voice folder holds downloaded models and a Python runtime (over 1 GB), the memory model 30 MB: all re-downloadable. `update-check`
    // is the scratch copy a new version is tried on, thrown away when the check ends.
    let mut excluded: Vec<PathBuf> = [data_dir.join("backups"), data_dir.join("voice"), data_dir.join("update-check"), crate::embed_model::model_dir(data_dir)].iter().map(|p| canonical_or_normalized(p)).collect();
    for p in extra_excludes {
        excluded.push(canonical_or_normalized(p));
    }
    let discovered = collect_snapshot_files(data_dir, &excluded)?;

    let dest_dir = dest
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    cleanup_stale_backup_temps(dest_dir);
    let mut guard = TempGuard(Some(temp_path_for(dest)));
    let tmp = guard.0.clone().unwrap_or_default();
    let file = create_owner_only(&tmp)
        .map_err(|e| format!("create backup temp file '{}': {e}", tmp.display()))?;
    let mut zip = BackupZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, file), now_ms);

    let mut manifest_files = Vec::with_capacity(discovered.len());
    let mut total_bytes: u64 = 0;
    for (rel, full_path) in discovered {
        let src = match std::fs::File::open(&full_path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("read '{}': {e}", full_path.display())),
        };
        let archive_path = format!("data/{rel}");
        let (size_bytes, sha256) = zip.add_file(&archive_path, &rel, src, chunk)?;
        total_bytes = total_bytes.saturating_add(size_bytes);
        manifest_files.push(BackupManifestFile { path: rel, archive_path, size_bytes, sha256 });
    }

    let mut manifest = BackupManifest {
        schema: BACKUP_MANIFEST_SCHEMA.to_string(),
        ergon_version: env!("CARGO_PKG_VERSION").to_string(),
        created_at_utc,
        created_at_ms: now_ms,
        file_count: manifest_files.len(),
        total_bytes,
        files: manifest_files,
        manifest_sha256: String::new(),
    };
    manifest.manifest_sha256 = manifest.compute_digest();
    let manifest_bytes = serde_json::to_vec(&manifest.to_json())
        .map_err(|e| format!("serialize backup manifest: {e}"))?;
    // The manifest goes last: it needs every member's digest, and readers find it by name.
    zip.add(BACKUP_MANIFEST_NAME, &manifest_bytes)?;

    let file = zip
        .finish()?
        .into_inner()
        .map_err(|e| format!("flush backup archive: {e}"))?;
    file.sync_all()
        .map_err(|e| format!("fsync backup archive: {e}"))?;
    let zip_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    drop(file);

    // Self-verify what actually landed on disk before it gets its real name.
    let check = verify_backup_archive_path(&tmp);
    if !check.valid {
        return Err(format!(
            "backup self-verification failed: {}",
            check.errors.join("; ")
        ));
    }
    commit_temp(&mut guard, dest)?;

    Ok(BuiltBackupArchive {
        zip_len,
        sha256: check.archive_sha256,
        manifest,
    })
}

// ---------------------------------------------------------------------------
// Backup Archive Verification (ZIP-slip, Symlink, CRC-32, Manifest & SHA-256)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BackupVerification {
    pub valid: bool,
    pub archive_sha256: String,
    pub manifest_sha256: String,
    pub expected_manifest_sha256: String,
    pub ergon_version: String,
    pub created_at_utc: String,
    pub file_count: usize,
    pub verified_files: usize,
    pub total_bytes: u64,
    pub errors: Vec<String>,
    pub manifest: Option<BackupManifest>,
}

impl BackupVerification {
    pub fn to_evidence_verification(&self, filename: Option<&str>) -> EvidenceVerification {
        let title = filename
            .and_then(|p| Path::new(p).file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("ergon-backup.zip")
            .to_string();
        let summary = if self.valid {
            format!(
                "Backup archive passed offline SHA-256 verification ({} files, {} bytes, Ergon {}).",
                self.verified_files, self.total_bytes, self.ergon_version
            )
        } else {
            format!(
                "Backup archive verification failed with {} issue(s).",
                self.errors.len()
            )
        };
        let manifest_ok = !self.expected_manifest_sha256.is_empty()
            && self.manifest_sha256 == self.expected_manifest_sha256;
        let items = vec![
            json!({
                "label": "Backup manifest digest",
                "status": if manifest_ok { "verified" } else { "tampered" },
                "detail": format!("{} files ({} bytes)", self.file_count, self.total_bytes),
                "sha256": self.manifest_sha256,
            }),
            json!({
                "label": "Archive member SHA-256 & path safety",
                "status": if self.valid { "verified" } else { "tampered" },
                "detail": format!("{}/{} files verified", self.verified_files, self.file_count),
                "sha256": self.archive_sha256,
            }),
        ];
        EvidenceVerification {
            valid: self.valid,
            kind: "backup_archive",
            title,
            receipt_chain_valid: None,
            bundle_hash_valid: Some(self.valid),
            manifest_valid: Some(manifest_ok),
            citations_valid: None,
            workspace_valid: None,
            receipt_count: 0,
            deliverable_count: self.verified_files,
            citation_count: 0,
            stale_citations: 0,
            broken_citations: 0,
            expected_sha256: self.expected_manifest_sha256.clone(),
            actual_sha256: self.archive_sha256.clone(),
            summary,
            errors: self.errors.clone(),
            items,
        }
    }
}

/// Independently verify a backup ZIP archive in memory:
/// - ZIP structure, local/central directory consistency, no duplicate entries
/// - Rejects any path traversal (zip-slip), absolute paths, backslashes, or symlinks
/// - Validates `backup-manifest.json` schema, counts, and canonical `manifest_sha256`
/// - Verifies CRC-32, byte size, and SHA-256 of EVERY member file
/// - Rejects any unmanifested extra entries in the archive
pub fn verify_backup_archive_bytes(bytes: &[u8]) -> BackupVerification {
    verify_backup_archive(std::io::Cursor::new(bytes))
}

/// [`verify_backup_archive_bytes`] for an archive on disk, streamed: memory
/// stays at one member at a time however large the archive is.
pub fn verify_backup_archive_path(path: &Path) -> BackupVerification {
    match std::fs::File::open(path) {
        Ok(f) => verify_backup_archive(std::io::BufReader::new(f)),
        Err(e) => BackupVerification {
            valid: false,
            archive_sha256: String::new(),
            manifest_sha256: String::new(),
            expected_manifest_sha256: String::new(),
            ergon_version: String::new(),
            created_at_utc: String::new(),
            file_count: 0,
            verified_files: 0,
            total_bytes: 0,
            errors: vec![format!("cannot read {}: {e}", path.display())],
            manifest: None,
        },
    }
}

/// Same checks as [`verify_backup_archive_bytes`] over any seekable source.
pub fn verify_backup_archive<R: Read + Seek>(mut src: R) -> BackupVerification {
    let mut errors = Vec::new();
    let archive_sha256 = match src
        .seek(SeekFrom::Start(0))
        .and_then(|_| sha256_reader(&mut src))
    {
        Ok(h) => h,
        Err(e) => {
            errors.push(format!("read backup archive: {e}"));
            String::new()
        }
    };

    let reader = match BackupZipReader::open(src) {
        Ok(r) => r,
        Err(e) => {
            errors.push(e);
            return BackupVerification {
                valid: false,
                archive_sha256,
                manifest_sha256: String::new(),
                expected_manifest_sha256: String::new(),
                ergon_version: String::new(),
                created_at_utc: String::new(),
                file_count: 0,
                verified_files: 0,
                total_bytes: 0,
                errors,
                manifest: None,
            };
        }
    };

    // Pass 1: Security scan EVERY ZIP entry BEFORE looking at the manifest.
    let entry_map = &reader.by_name;
    for entry in &reader.entries {
        if let Err(e) = validate_safe_rel_path(&entry.name) {
            errors.push(format!("unsafe ZIP entry '{}': {e}", entry.name));
        }
        if entry.is_symlink_or_special() {
            errors.push(format!(
                "ZIP entry '{}' is a symlink or special file (forbidden)",
                entry.name
            ));
        }
    }

    let Some(&manifest_idx) = entry_map.get(BACKUP_MANIFEST_NAME) else {
        errors.push(format!("ZIP archive is missing {BACKUP_MANIFEST_NAME}"));
        return BackupVerification {
            valid: false,
            archive_sha256,
            manifest_sha256: String::new(),
            expected_manifest_sha256: String::new(),
            ergon_version: String::new(),
            created_at_utc: String::new(),
            file_count: 0,
            verified_files: 0,
            total_bytes: 0,
            errors,
            manifest: None,
        };
    };

    let manifest_bytes = match reader.read_entry(&reader.entries[manifest_idx]) {
        Ok(b) => b,
        Err(e) => {
            errors.push(format!("cannot read {BACKUP_MANIFEST_NAME}: {e}"));
            return BackupVerification {
                valid: false,
                archive_sha256,
                manifest_sha256: String::new(),
                expected_manifest_sha256: String::new(),
                ergon_version: String::new(),
                created_at_utc: String::new(),
                file_count: 0,
                verified_files: 0,
                total_bytes: 0,
                errors,
                manifest: None,
            };
        }
    };

    let manifest_val: Value = match serde_json::from_slice(&manifest_bytes) {
        Ok(v) => v,
        Err(e) => {
            errors.push(format!("invalid JSON in {BACKUP_MANIFEST_NAME}: {e}"));
            return BackupVerification {
                valid: false,
                archive_sha256,
                manifest_sha256: String::new(),
                expected_manifest_sha256: String::new(),
                ergon_version: String::new(),
                created_at_utc: String::new(),
                file_count: 0,
                verified_files: 0,
                total_bytes: 0,
                errors,
                manifest: None,
            };
        }
    };

    let manifest = match BackupManifest::from_json(&manifest_val) {
        Ok(m) => m,
        Err(e) => {
            errors.push(e);
            return BackupVerification {
                valid: false,
                archive_sha256,
                manifest_sha256: String::new(),
                expected_manifest_sha256: String::new(),
                ergon_version: String::new(),
                created_at_utc: String::new(),
                file_count: 0,
                verified_files: 0,
                total_bytes: 0,
                errors,
                manifest: None,
            };
        }
    };

    if manifest.schema != BACKUP_MANIFEST_SCHEMA {
        errors.push(format!(
            "unexpected backup manifest schema '{}'",
            manifest.schema
        ));
    }
    if manifest.file_count != manifest.files.len() {
        errors.push(format!(
            "manifest file_count ({}) does not match files length ({})",
            manifest.file_count,
            manifest.files.len()
        ));
    }
    let expected_manifest_sha256 = manifest.compute_digest();
    if manifest.manifest_sha256 != expected_manifest_sha256 {
        errors.push("manifest_sha256 mismatch — backup manifest was tampered with".to_string());
    }

    let mut expected_archive_paths: HashSet<String> = HashSet::with_capacity(manifest.files.len() + 1);
    expected_archive_paths.insert(BACKUP_MANIFEST_NAME.to_string());
    let mut seen_rel_paths: HashSet<String> = HashSet::with_capacity(manifest.files.len());
    let mut verified_files = 0usize;
    let mut summed_bytes = 0u64;

    for mf in &manifest.files {
        if let Err(e) = validate_safe_rel_path(&mf.path) {
            errors.push(format!("unsafe manifest path '{}': {e}", mf.path));
            continue;
        }
        if let Err(e) = validate_safe_rel_path(&mf.archive_path) {
            errors.push(format!(
                "unsafe manifest archive_path '{}': {e}",
                mf.archive_path
            ));
            continue;
        }
        if !seen_rel_paths.insert(mf.path.clone()) {
            errors.push(format!("duplicate manifest path '{}'", mf.path));
            continue;
        }
        expected_archive_paths.extend(reader.pieces(&mf.archive_path, &mf.path));
        summed_bytes = summed_bytes.saturating_add(mf.size_bytes);

        if !entry_map.contains_key(&mf.archive_path) {
            errors.push(format!(
                "manifest file '{}' (archive '{}') is missing from ZIP",
                mf.path, mf.archive_path
            ));
            continue;
        }
        match reader.read_file(&mf.archive_path, &mf.path, |_| Ok(())) {
            Ok((size, actual_sha)) => {
                if size != mf.size_bytes {
                    errors.push(format!(
                        "file '{}' byte size mismatch (expected {}, got {})",
                        mf.path, mf.size_bytes, size
                    ));
                    continue;
                }
                if actual_sha != mf.sha256 {
                    errors.push(format!(
                        "file '{}' SHA-256 mismatch (tampered or corrupted)",
                        mf.path
                    ));
                    continue;
                }
                verified_files += 1;
            }
            Err(e) => {
                errors.push(format!("failed to read '{}': {e}", mf.path));
            }
        }
    }

    if summed_bytes != manifest.total_bytes {
        errors.push(format!(
            "manifest total_bytes ({}) does not match summed file sizes ({summed_bytes})",
            manifest.total_bytes
        ));
    }

    for name in entry_map.keys() {
        if !expected_archive_paths.contains(name) {
            errors.push(format!(
                "ZIP archive contains unmanifested entry '{name}'"
            ));
        }
    }

    let valid = errors.is_empty() && verified_files == manifest.files.len();
    BackupVerification {
        valid,
        archive_sha256,
        manifest_sha256: manifest.manifest_sha256.clone(),
        expected_manifest_sha256,
        ergon_version: manifest.ergon_version.clone(),
        created_at_utc: manifest.created_at_utc.clone(),
        file_count: manifest.files.len(),
        verified_files,
        total_bytes: manifest.total_bytes,
        errors,
        manifest: Some(manifest),
    }
}

/// Cross-check a restored (or live) `data_dir` on disk against a verified backup manifest.
pub fn verify_data_dir_against_manifest(
    data_dir: &Path,
    manifest: &BackupManifest,
) -> Result<usize, Vec<String>> {
    let mut errs = Vec::new();
    let canonical_root = match std::fs::canonicalize(data_dir) {
        Ok(c) => c,
        Err(e) => return Err(vec![format!("cannot access data_dir '{}': {e}", data_dir.display())]),
    };
    let mut matched = 0usize;
    for mf in &manifest.files {
        if let Err(e) = validate_safe_rel_path(&mf.path) {
            errs.push(e);
            continue;
        }
        let resolved = match sandbox_path_resolving(&canonical_root, &mf.path, true) {
            Ok(p) => p,
            Err(e) => {
                errs.push(format!("file '{}' path check failed: {e}", mf.path));
                continue;
            }
        };
        let meta = match std::fs::symlink_metadata(&resolved) {
            Ok(m) => m,
            Err(_) => {
                errs.push(format!("restored file '{}' is missing on disk", mf.path));
                continue;
            }
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            errs.push(format!("restored path '{}' is not a regular file", mf.path));
            continue;
        }
        if meta.len() != mf.size_bytes {
            errs.push(format!(
                "restored file '{}' size mismatch (expected {}, got {})",
                mf.path,
                mf.size_bytes,
                meta.len()
            ));
            continue;
        }
        match sha256_file(&resolved) {
            Ok(actual) if actual == mf.sha256 => matched += 1,
            Ok(_) => errs.push(format!("restored file '{}' SHA-256 mismatch on disk", mf.path)),
            Err(e) => errs.push(format!("cannot read restored file '{}': {e}", mf.path)),
        }
    }
    if errs.is_empty() {
        Ok(matched)
    } else {
        Err(errs)
    }
}

pub fn verify_backup_file(
    archive_path: &Path,
    check_data_dir: Option<&Path>,
) -> EvidenceVerification {
    let label = archive_path.to_string_lossy().into_owned();
    let file = match std::fs::File::open(archive_path) {
        Ok(f) => f,
        Err(e) => {
            return EvidenceVerification {
                valid: false,
                kind: "backup_archive",
                title: archive_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("backup.zip")
                    .to_string(),
                receipt_chain_valid: None,
                bundle_hash_valid: Some(false),
                manifest_valid: None,
                citations_valid: None,
                workspace_valid: None,
                receipt_count: 0,
                deliverable_count: 0,
                citation_count: 0,
                stale_citations: 0,
                broken_citations: 0,
                expected_sha256: String::new(),
                actual_sha256: String::new(),
                summary: format!("Cannot read backup archive: {e}"),
                errors: vec![format!("cannot read {label}: {e}")],
                items: Vec::new(),
            };
        }
    };
    let bv = verify_backup_archive(std::io::BufReader::new(file));
    let mut ev = bv.to_evidence_verification(Some(&label));
    if let (Some(dir), Some(manifest)) = (check_data_dir, bv.manifest.as_ref()) {
        match verify_data_dir_against_manifest(dir, manifest) {
            Ok(n) => {
                ev.workspace_valid = Some(true);
                ev.items.push(json!({
                    "label": "Data directory files on disk",
                    "status": "verified",
                    "detail": format!("{n} files matched manifest SHA-256"),
                }));
            }
            Err(disk_errs) => {
                ev.valid = false;
                ev.workspace_valid = Some(false);
                ev.items.push(json!({
                    "label": "Data directory files on disk",
                    "status": "tampered",
                    "detail": format!("{} mismatch(es)", disk_errs.len()),
                }));
                ev.errors.extend(disk_errs);
                ev.summary = format!(
                    "Backup verification against data directory failed with {} issue(s).",
                    ev.errors.len()
                );
            }
        }
    }
    ev
}

// ---------------------------------------------------------------------------
// Retention Pruning & Listing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BackupListEntry {
    pub name: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_ms: u64,
    pub sha256: Option<String>,
    pub created_at_utc: Option<String>,
    pub file_count: Option<usize>,
    pub kind: &'static str,
}

impl BackupListEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "size_bytes": self.size_bytes,
            "modified_ms": self.modified_ms,
            "sha256": self.sha256,
            "created_at_utc": self.created_at_utc,
            "file_count": self.file_count,
            "kind": self.kind,
        })
    }
}

fn read_sidecar_sha256(zip_path: &Path) -> Option<String> {
    let sidecar = PathBuf::from(format!("{}.sha256", zip_path.display()));
    let text = std::fs::read_to_string(sidecar).ok()?;
    let token = text.split_whitespace().next()?.trim().to_ascii_lowercase();
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token)
    } else {
        None
    }
}

fn read_manifest_json(zip_path: &Path) -> Option<Value> {
    let file = std::fs::File::open(zip_path).ok()?;
    let reader = BackupZipReader::open(std::io::BufReader::new(file)).ok()?;
    let entry = reader.entries.iter().find(|e| e.name == BACKUP_MANIFEST_NAME)?;
    serde_json::from_slice(&reader.read_entry(entry).ok()?).ok()
}

fn peek_manifest_meta(zip_path: &Path) -> (Option<String>, Option<usize>) {
    let Some(v) = read_manifest_json(zip_path) else {
        return (None, None);
    };
    (v["created_at_utc"].as_str().map(str::to_string), v["file_count"].as_u64().map(|n| n as usize))
}

/// One backup run or rewrite at a time in a backup folder, whoever asks; other folders never wait.
fn run_key(dir: &Path) -> PathBuf {
    dir.join(".backup-run")
}

/// Rewrites a finished backup in place. Each file passes through `keep(path, bytes)`, which gives back the bytes to keep
/// or `None` to leave the file out. The manifest and digests are rebuilt and the result verified before it replaces the
/// original, so it restores like any other and keeps its name and date. An error leaves the original as it was.
pub fn rewrite_backup(zip_path: &Path, keep: &dyn Fn(&str, Vec<u8>) -> Option<Vec<u8>>) -> Result<(), String> {
    lock_file!(run_key(zip_path.parent().unwrap_or(Path::new(""))));
    let old = BackupManifest::from_json(&read_manifest_json(zip_path).ok_or("not a readable backup")?)?;
    let src = std::fs::File::open(zip_path).map_err(|e| format!("open '{}': {e}", zip_path.display()))?;
    let reader = BackupZipReader::open(std::io::BufReader::new(src))?;
    let mut guard = TempGuard(Some(temp_path_for(zip_path)));
    let tmp = guard.0.clone().unwrap_or_default();
    let out = create_owner_only(&tmp).map_err(|e| format!("create backup temp file '{}': {e}", tmp.display()))?;
    let mut zip = BackupZipWriter::new(std::io::BufWriter::with_capacity(1 << 20, out), old.created_at_ms);
    let (mut files, mut total_bytes) = (Vec::new(), 0u64);
    for f in &old.files {
        let entry = reader.entries.iter().find(|e| e.name == f.archive_path).ok_or_else(|| format!("'{}' is missing from the backup", f.path))?;
        let Some(bytes) = keep(&f.path, reader.read_entry(entry)?) else { continue };
        zip.add(&f.archive_path, &bytes)?;
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        files.push(BackupManifestFile { path: f.path.clone(), archive_path: f.archive_path.clone(), size_bytes: bytes.len() as u64, sha256: sha256_hex(&bytes) });
    }
    let mut manifest = BackupManifest { file_count: files.len(), total_bytes, files, manifest_sha256: String::new(), ..old };
    manifest.manifest_sha256 = manifest.compute_digest();
    let manifest_bytes = serde_json::to_vec_pretty(&manifest.to_json()).map_err(|e| format!("serialize backup manifest: {e}"))?;
    zip.add(BACKUP_MANIFEST_NAME, &manifest_bytes)?;
    let file = zip.finish()?.into_inner().map_err(|e| format!("flush backup archive: {e}"))?;
    file.sync_all().map_err(|e| format!("fsync backup archive: {e}"))?;
    drop(file);
    let check = verify_backup_archive_path(&tmp);
    if !check.valid {
        return Err(format!("the rewritten backup did not verify, so the original was kept: {}", check.errors.join("; ")));
    }
    commit_temp(&mut guard, zip_path)?;
    let name = zip_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    atomic_write_bytes(&PathBuf::from(format!("{}.sha256", zip_path.display())), format!("{}  {name}\n", check.archive_sha256).as_bytes()).map_err(|e| format!("write sha256 sidecar: {e}"))
}

/// Backups in `dir` (regular and pre-restore) that hold a file under `prefix`, a folder inside the data folder
/// such as "people/lee/".
pub fn backups_holding(dir: &Path, prefix: &str) -> Vec<BackupListEntry> {
    let holds = |b: &BackupListEntry| {
        read_manifest_json(&b.path).is_some_and(|m| m["files"].as_array().into_iter().flatten().any(|f| f["path"].as_str().is_some_and(|p| p.starts_with(prefix))))
    };
    list_backups(dir).into_iter().filter(holds).collect()
}

/// List verified Ergon backup archives inside `backup_dir` (newest first).
pub fn list_backups(backup_dir: &Path) -> Vec<BackupListEntry> {
    let Ok(rd) = std::fs::read_dir(backup_dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".zip") {
            continue;
        }
        let kind = if name.starts_with("ergon-backup-") {
            "backup"
        } else if name.starts_with("pre-restore-") {
            "pre_restore"
        } else {
            continue;
        };
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let path = entry.path();
        let modified_ms = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let sha256 = backup_sha256(&path).ok();
        let (created_at_utc, file_count) = peek_manifest_meta(&path);
        items.push(BackupListEntry {
            name,
            path,
            size_bytes: meta.len(),
            modified_ms,
            sha256,
            created_at_utc,
            file_count,
            kind,
        });
    }
    items.sort_by(|a, b| b.name.cmp(&a.name).then_with(|| b.modified_ms.cmp(&a.modified_ms)));
    items
}

/// Prune oldest `ergon-backup-*.zip` files (and their `.sha256` sidecars) so at most
/// `keep` regular backups remain in `dir`. Returns names of pruned archives.
pub fn prune_backups_in_dir(dir: &Path, keep: usize) -> Vec<String> {
    if keep == 0 {
        return Vec::new();
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut zips: Vec<(String, PathBuf)> = Vec::new();
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("ergon-backup-")
            && name.ends_with(".zip")
            && entry.file_type().map(|ft| ft.is_file()).unwrap_or(false)
        {
            zips.push((name, entry.path()));
        }
    }
    // Filenames include UTC timestamp YYYYMMDD-HHMMSS-mmmZ, so descending sort puts newest first.
    zips.sort_by(|a, b| b.0.cmp(&a.0));
    let mut pruned = Vec::new();
    if zips.len() > keep {
        for (name, path) in zips.into_iter().skip(keep) {
            if std::fs::remove_file(&path).is_ok() {
                let sidecar = PathBuf::from(format!("{}.sha256", path.display()));
                let _ = std::fs::remove_file(sidecar);
                pruned.push(name);
            }
        }
    }
    pruned
}

// ---------------------------------------------------------------------------
// AWS SigV4 S3 Upload (Zero Extra Dependencies)
// ---------------------------------------------------------------------------

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn aws_uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved || (!encode_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct SignedS3PutRequest {
    pub url: String,
    pub host: String,
    pub canonical_uri: String,
    pub amz_date: String,
    pub payload_sha256: String,
    pub authorization: String,
    pub session_token: Option<String>,
}

fn parse_s3_endpoint(
    endpoint: Option<&str>,
    bucket: &str,
    region: &str,
    object_key: &str,
    path_style: bool,
) -> Result<(String, String, String), String> {
    let default_ep = format!("https://s3.{region}.amazonaws.com");
    let raw_ep = endpoint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_ep);
    let (scheme, rest) = if let Some(r) = raw_ep.strip_prefix("https://") {
        ("https", r)
    } else if let Some(r) = raw_ep.strip_prefix("http://") {
        ("http", r)
    } else {
        return Err("S3 endpoint must start with http:// or https://".to_string());
    };
    let (authority, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], rest[idx..].trim_end_matches('/')),
        None => (rest, ""),
    };
    if authority.is_empty() {
        return Err("S3 endpoint is missing host".to_string());
    }
    let clean_key = object_key.trim_start_matches('/');
    let host_only = authority.split(':').next().unwrap_or(authority);
    let is_ip_or_local = host_only == "localhost"
        || host_only.parse::<std::net::IpAddr>().is_ok()
        || host_only.starts_with('[');
    let use_path_style = path_style || is_ip_or_local || !base_path.is_empty();
    let (host_header, canonical_uri) = if use_path_style {
        let mut uri = String::new();
        if !base_path.is_empty() {
            uri.push_str(&aws_uri_encode(base_path, false));
        }
        uri.push('/');
        uri.push_str(&aws_uri_encode(bucket, true));
        uri.push('/');
        uri.push_str(&aws_uri_encode(clean_key, false));
        (authority.to_ascii_lowercase(), uri)
    } else {
        let host = format!("{}.{}", bucket.to_ascii_lowercase(), authority.to_ascii_lowercase());
        let uri = format!("/{}", aws_uri_encode(clean_key, false));
        (host, uri)
    };
    let url = format!("{scheme}://{host_header}{canonical_uri}");
    Ok((url, host_header, canonical_uri))
}

/// Build an AWS Signature Version 4 signed PUT request for an S3-compatible endpoint.
#[allow(clippy::too_many_arguments)] // each arg is a distinct SigV4 input
pub fn build_sigv4_s3_put(
    endpoint: Option<&str>,
    bucket: &str,
    region: &str,
    object_key: &str,
    path_style: bool,
    payload_sha256: &str,
    creds: &S3Credentials,
    now_ms: u64,
) -> Result<SignedS3PutRequest, String> {
    let target = (endpoint, bucket, region, object_key, path_style);
    sign_s3_request("PUT", target, &[], payload_sha256, creds, now_ms)
}

/// (endpoint, bucket, region, object key, path style)
type S3Target<'a> = (Option<&'a str>, &'a str, &'a str, &'a str, bool);

/// SigV4-sign one S3 request; `query` pairs become the canonical query string.
fn sign_s3_request(
    method: &str,
    (endpoint, bucket, region, object_key, path_style): S3Target,
    query: &[(&str, &str)],
    payload_sha256: &str,
    creds: &S3Credentials,
    now_ms: u64,
) -> Result<SignedS3PutRequest, String> {
    let (mut url, host, canonical_uri) =
        parse_s3_endpoint(endpoint, bucket, region, object_key, path_style)?;
    let mut pairs: Vec<(String, String)> = query
        .iter()
        .map(|(k, v)| (aws_uri_encode(k, true), aws_uri_encode(v, true)))
        .collect();
    pairs.sort();
    let canonical_query = pairs
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&");
    if !canonical_query.is_empty() {
        url = format!("{url}?{canonical_query}");
    }
    let (y, m, d) = records::civil_from_millis(now_ms);
    let secs_in_day = (now_ms / 1_000) % 86_400;
    let hh = secs_in_day / 3_600;
    let mm = (secs_in_day % 3_600) / 60;
    let ss = secs_in_day % 60;
    let date_stamp = format!("{y:04}{m:02}{d:02}");
    let amz_date = format!("{date_stamp}T{hh:02}{mm:02}{ss:02}Z");
    let payload_sha256 = payload_sha256.to_ascii_lowercase();

    let mut headers: BTreeMap<&str, String> = BTreeMap::new();
    headers.insert("host", host.clone());
    headers.insert("x-amz-content-sha256", payload_sha256.clone());
    headers.insert("x-amz-date", amz_date.clone());
    if let Some(ref tok) = creds.session_token {
        headers.insert("x-amz-security-token", tok.trim().to_string());
    }

    let mut canonical_headers = String::new();
    let mut signed_header_names = Vec::with_capacity(headers.len());
    for (k, v) in &headers {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v.trim());
        canonical_headers.push('\n');
        signed_header_names.push(*k);
    }
    let signed_headers = signed_header_names.join(";");

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_sha256}"
    );
    let canonical_request_hash = sha256_hex(canonical_request.as_bytes());
    let credential_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{canonical_request_hash}"
    );

    let k_date = hmac_sha256(
        format!("AWS4{}", creds.secret_key).as_bytes(),
        date_stamp.as_bytes(),
    );
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
        creds.access_key
    );

    Ok(SignedS3PutRequest {
        url,
        host,
        canonical_uri,
        amz_date,
        payload_sha256,
        authorization,
        session_token: creds.session_token.clone(),
    })
}

/// One signed S3 request with a streamed body of `len` bytes. Returns the
/// URL and the response headers' ETag and body (multipart needs both).
#[allow(clippy::too_many_arguments)] // each arg is a distinct part of the request
fn s3_request(
    offsite: &BackupOffsiteConfig,
    method: &str,
    object_key: &str,
    query: &[(&str, &str)],
    content_type: &str,
    body: impl Read,
    len: u64,
    payload_sha256: &str,
    creds: &S3Credentials,
) -> Result<(String, String, String), String> {
    let bucket = offsite
        .s3_bucket
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("S3 offsite bucket is not configured")?;
    let target = (offsite.s3_endpoint.as_deref(), bucket, offsite.s3_region.as_str(), object_key, offsite.s3_path_style);
    let signed = sign_s3_request(method, target, query, payload_sha256, creds, records::now_millis())?;

    // Per-socket-op timeouts, not a whole-request one: a large archive can
    // legitimately take longer than any fixed total to upload.
    let agent = crate::tls::agent()
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(120))
        .timeout_write(std::time::Duration::from_secs(120))
        .build();
    let mut req = agent
        .request(method, &signed.url)
        .set("Host", &signed.host)
        .set("Content-Type", content_type)
        .set("Content-Length", &len.to_string())
        .set("x-amz-date", &signed.amz_date)
        .set("x-amz-content-sha256", &signed.payload_sha256)
        .set("Authorization", &signed.authorization);
    if let Some(ref tok) = signed.session_token {
        req = req.set("x-amz-security-token", tok);
    }
    match req.send(body) {
        Ok(resp) if (200..300).contains(&resp.status()) => {
            let etag = resp.header("ETag").unwrap_or("").to_string();
            let mut text = String::new();
            let _ = resp.into_reader().take(1 << 20).read_to_string(&mut text);
            let url = signed.url.split('?').next().unwrap_or("").to_string();
            Ok((url, etag, text))
        }
        Ok(resp) => Err(format!("S3 {method} returned HTTP {}", resp.status())),
        Err(ureq::Error::Status(code, _)) => Err(format!("S3 {method} failed with HTTP {code}")),
        Err(ureq::Error::Transport(t)) => Err(format!("S3 {method} transport error: {}", t.kind())),
    }
}

/// PUT `body` (`len` bytes, SHA-256 `payload_sha256`) as one object, streamed.
fn s3_put_object(
    offsite: &BackupOffsiteConfig,
    object_key: &str,
    content_type: &str,
    body: impl Read,
    len: u64,
    payload_sha256: &str,
    creds: &S3Credentials,
) -> Result<String, String> {
    s3_request(offsite, "PUT", object_key, &[], content_type, body, len, payload_sha256, creds)
        .map(|(url, _, _)| url)
}

/// A single PUT stops at 5 GB, so larger archives go up in parts.
const S3_MULTIPART_ABOVE: u64 = 4 * 1024 * 1024 * 1024;
const S3_PART_BYTES: u64 = 256 * 1024 * 1024;

/// Upload the archive at `path`: one PUT up to `multipart_above` bytes,
/// otherwise a multipart upload of `part_bytes` parts. Each part is hashed
/// in one streamed pass and sent in another, so memory stays flat. A failed
/// multipart upload is aborted so no half-object lingers in the bucket.
#[allow(clippy::too_many_arguments)]
fn s3_upload_file(
    offsite: &BackupOffsiteConfig,
    object_key: &str,
    path: &Path,
    len: u64,
    sha256: &str,
    creds: &S3Credentials,
    multipart_above: u64,
    part_bytes: u64,
) -> Result<String, String> {
    use std::io::{Seek, SeekFrom};
    let open = || std::fs::File::open(path).map_err(|e| format!("open backup archive for upload: {e}"));
    if len <= multipart_above {
        return s3_put_object(offsite, object_key, "application/zip", std::io::BufReader::new(open()?), len, sha256, creds);
    }
    let empty = sha256_hex(b"");
    let (_, _, created) = s3_request(offsite, "POST", object_key, &[("uploads", "")], "application/zip", std::io::empty(), 0, &empty, creds)?;
    let upload_id = xml_tag(&created, "UploadId").ok_or("S3 did not return an UploadId")?;
    let parts = (|| {
        let mut done = String::new();
        let mut offset = 0u64;
        let mut number = 1u32;
        while offset < len {
            let size = part_bytes.min(len - offset);
            let mut f = open()?;
            f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let mut hasher = sha2::Sha256::new();
            std::io::copy(&mut (&mut f).take(size), &mut hasher).map_err(|e| e.to_string())?;
            let part_sha = hex_lower(&hasher.finalize());
            f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
            let n = number.to_string();
            let query = [("partNumber", n.as_str()), ("uploadId", upload_id.as_str())];
            let (_, etag, _) = s3_request(offsite, "PUT", object_key, &query, "application/octet-stream", std::io::BufReader::new(f.take(size)), size, &part_sha, creds)?;
            done.push_str(&format!("<Part><PartNumber>{number}</PartNumber><ETag>{etag}</ETag></Part>"));
            offset += size;
            number += 1;
        }
        Ok::<_, String>(done)
    })();
    let finish = parts.and_then(|done| {
        let body = format!("<CompleteMultipartUpload>{done}</CompleteMultipartUpload>");
        let (url, _, reply) = s3_request(offsite, "POST", object_key, &[("uploadId", upload_id.as_str())], "application/xml", body.as_bytes(), body.len() as u64, &sha256_hex(body.as_bytes()), creds)?;
        // S3 can answer 200 with an error document for a failed completion.
        if reply.contains("<Error>") {
            return Err(format!("S3 multipart completion failed: {}", xml_tag(&reply, "Code").unwrap_or_default()));
        }
        Ok(url)
    });
    if finish.is_err() {
        let _ = s3_request(offsite, "DELETE", object_key, &[("uploadId", upload_id.as_str())], "application/xml", std::io::empty(), 0, &empty, creds);
    }
    finish
}

fn xml_tag(xml: &str, tag: &str) -> Option<String> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = xml[start..].find(&format!("</{tag}>"))? + start;
    Some(xml[start..end].to_string())
}

/// Parse a CLI `--offsite` string into a `BackupOffsiteConfig`.
/// Accepts:
/// - `s3://<bucket>[/<prefix>]`
/// - `http(s)://<endpoint>/<bucket>[/<prefix>]`
/// - Local folder path
pub fn parse_offsite_target(raw: &str) -> Result<BackupOffsiteConfig, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(BackupOffsiteConfig::default());
    }
    if let Some(rest) = trimmed.strip_prefix("s3://") {
        let mut parts = rest.splitn(2, '/');
        let bucket = parts.next().unwrap_or("").trim();
        let prefix = parts.next().unwrap_or("").trim().trim_matches('/');
        if bucket.is_empty() {
            return Err("s3:// URL must include a bucket name".to_string());
        }
        let region = std::env::var("ERGON_BACKUP_S3_REGION")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_S3_REGION.to_string());
        let endpoint = std::env::var("ERGON_BACKUP_S3_ENDPOINT")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        return Ok(BackupOffsiteConfig {
            kind: "s3".to_string(),
            folder_path: None,
            s3_endpoint: endpoint,
            s3_bucket: Some(bucket.to_string()),
            s3_region: region,
            s3_prefix: prefix.to_string(),
            s3_path_style: true,
        });
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let scheme_end = trimmed.find("://").unwrap() + 3;
        let after_scheme = &trimmed[scheme_end..];
        let (authority, path_part) = after_scheme
            .split_once('/')
            .ok_or("HTTP(S) S3 URL must include /<bucket>")?;
        let mut segs = path_part.trim_matches('/').splitn(2, '/');
        let bucket = segs.next().unwrap_or("").trim();
        let prefix = segs.next().unwrap_or("").trim().trim_matches('/');
        if bucket.is_empty() {
            return Err("HTTP(S) S3 URL must include a bucket name".to_string());
        }
        let endpoint = format!("{}{authority}", &trimmed[..scheme_end]);
        let region = std::env::var("ERGON_BACKUP_S3_REGION")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_S3_REGION.to_string());
        return Ok(BackupOffsiteConfig {
            kind: "s3".to_string(),
            folder_path: None,
            s3_endpoint: Some(endpoint),
            s3_bucket: Some(bucket.to_string()),
            s3_region: region,
            s3_prefix: prefix.to_string(),
            s3_path_style: true,
        });
    }
    Ok(BackupOffsiteConfig {
        kind: "folder".to_string(),
        folder_path: Some(trimmed.to_string()),
        ..BackupOffsiteConfig::default()
    })
}

// ---------------------------------------------------------------------------
// Backup Execution (Local + Retention + Offsite)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct OffsiteSyncReport {
    pub kind: String,
    pub ok: bool,
    pub target: String,
    pub pruned: Vec<String>,
    pub detail: String,
}

impl OffsiteSyncReport {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "ok": self.ok,
            "target": self.target,
            "pruned": self.pruned,
            "detail": self.detail,
        })
    }
}

#[derive(Clone, Debug)]
pub struct BackupRunReport {
    pub filename: String,
    pub path: PathBuf,
    pub sha256_path: PathBuf,
    pub sha256: String,
    pub manifest_sha256: String,
    pub file_count: usize,
    pub total_bytes: u64,
    pub zip_bytes: u64,
    pub created_at_utc: String,
    pub created_at_ms: u64,
    pub pruned_local: Vec<String>,
    pub offsite: Option<OffsiteSyncReport>,
}

impl BackupRunReport {
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "filename": self.filename,
            "path": self.path.to_string_lossy(),
            "sha256_path": self.sha256_path.to_string_lossy(),
            "sha256": self.sha256,
            "manifest_sha256": self.manifest_sha256,
            "file_count": self.file_count,
            "total_bytes": self.total_bytes,
            "zip_bytes": self.zip_bytes,
            "created_at_utc": self.created_at_utc,
            "created_at_ms": self.created_at_ms,
            "pruned_local": self.pruned_local,
            "offsite": self.offsite.as_ref().map(OffsiteSyncReport::to_json),
        })
    }
}

fn pick_unique_backup_path(dir: &Path, created_at_ms: u64, prefix: &str) -> (String, PathBuf) {
    let stamp = format_archive_stamp(created_at_ms);
    let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let base_name = format!("{prefix}-{stamp}.zip");
    let candidate = dir.join(&base_name);
    if !candidate.exists() {
        return (base_name, candidate);
    }
    for n in 1..=9999u64 {
        let name = format!("{prefix}-{stamp}-{:02}.zip", (seq + n) % 10_000);
        let p = dir.join(&name);
        if !p.exists() {
            return (name, p);
        }
    }
    (base_name, candidate)
}

/// Run a full verified backup of `data_dir`:
/// - Writes verified ZIP + `.sha256` sidecar atomically
/// - Self-verifies the written archive immediately
/// - Applies local retention pruning (`keep` count)
/// - Replicates to configured offsite target (`folder` or `s3`)
/// - Updates `backup_state.json`
pub fn run_backup_with_config(
    data_dir: &Path,
    cfg: &BackupConfig,
    explicit_out: Option<&Path>,
) -> Result<BackupRunReport, String> {
    cfg.validate()?;
    let local_dir = cfg.effective_local_dir(data_dir);
    lock_file!(run_key(&local_dir));
    let mut excludes = vec![local_dir.clone()];
    if cfg.offsite.kind == "folder" {
        if let Some(ref f) = cfg.offsite.folder_path {
            excludes.push(PathBuf::from(f));
        }
    }
    if let Some(out) = explicit_out {
        excludes.push(out.to_path_buf());
    }

    let stamp_ms = records::now_millis();
    let (target_dir, filename, archive_path, apply_retention) = match explicit_out {
        Some(p) if p.to_string_lossy().to_ascii_lowercase().ends_with(".zip") => {
            let parent = p
                .parent()
                .filter(|d| !d.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf();
            std::fs::create_dir_all(&parent)
                .map_err(|e| format!("create output directory '{}': {e}", parent.display()))?;
            let fname = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("ergon-backup.zip")
                .to_string();
            (parent, fname, p.to_path_buf(), false)
        }
        Some(dir) => {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("create output directory '{}': {e}", dir.display()))?;
            let (fname, full) = pick_unique_backup_path(dir, stamp_ms, "ergon-backup");
            (dir.to_path_buf(), fname, full, true)
        }
        None => {
            std::fs::create_dir_all(&local_dir)
                .map_err(|e| format!("create backup directory '{}': {e}", local_dir.display()))?;
            let (fname, full) = pick_unique_backup_path(&local_dir, stamp_ms, "ergon-backup");
            (local_dir.clone(), fname, full, true)
        }
    };

    // Streams to a temp beside `archive_path`, verifies it, then renames it in.
    let built = build_backup_archive(data_dir, &excludes, &archive_path)?;
    let sha256_path = PathBuf::from(format!("{}.sha256", archive_path.display()));
    let sha256_body = format!("{}  {filename}\n", built.sha256);
    atomic_write_bytes(&sha256_path, sha256_body.as_bytes())
        .map_err(|e| format!("write sha256 sidecar: {e}"))?;

    let pruned_local = if apply_retention || filename.starts_with("ergon-backup-") {
        prune_backups_in_dir(&target_dir, cfg.retention_count)
    } else {
        Vec::new()
    };

    // Optional offsite sync
    let offsite_report = match cfg.offsite.kind.as_str() {
        "folder" => {
            let dest_root = PathBuf::from(
                cfg.offsite
                    .folder_path
                    .as_deref()
                    .unwrap_or("")
                    .trim(),
            );
            let sync_res: Result<OffsiteSyncReport, String> = (|| {
                std::fs::create_dir_all(&dest_root).map_err(|e| {
                    format!("create offsite directory '{}': {e}", dest_root.display())
                })?;
                let dest_zip = dest_root.join(&filename);
                cleanup_stale_backup_temps(&dest_root);
                copy_file_atomic(&archive_path, &dest_zip)
                    .map_err(|e| format!("write offsite backup: {e}"))?;
                let dest_sha = PathBuf::from(format!("{}.sha256", dest_zip.display()));
                atomic_write_bytes(&dest_sha, sha256_body.as_bytes())
                    .map_err(|e| format!("write offsite sha256: {e}"))?;
                // Verify copied bytes on disk match SHA-256.
                let copied = sha256_file(&dest_zip)
                    .map_err(|e| format!("re-read offsite backup: {e}"))?;
                if copied != built.sha256 {
                    return Err("offsite backup copy SHA-256 verification failed".to_string());
                }
                let pruned = prune_backups_in_dir(&dest_root, cfg.retention_count);
                Ok(OffsiteSyncReport {
                    kind: "folder".to_string(),
                    ok: true,
                    target: dest_zip.to_string_lossy().into_owned(),
                    pruned,
                    detail: "verified offsite folder copy".to_string(),
                })
            })();
            match sync_res {
                Ok(r) => Some(r),
                Err(e) => {
                    let mut st = load_backup_state(data_dir);
                    st.last_run_ms = Some(built.manifest.created_at_ms);
                    st.last_backup_name = Some(filename.clone());
                    st.last_backup_sha256 = Some(built.sha256.clone());
                    st.last_offsite_status = Some(format!("error: {e}"));
                    st.last_error = Some(e.clone());
                    save_backup_state(data_dir, &st);
                    return Err(format!("offsite folder sync failed: {e}"));
                }
            }
        }
        "s3" => {
            let creds = match s3_credentials_from_env() {
                Some(c) => c,
                None => {
                    let msg = "S3 offsite configured but ERGON_BACKUP_S3_ACCESS_KEY / ERGON_BACKUP_S3_SECRET_KEY are not set".to_string();
                    let mut st = load_backup_state(data_dir);
                    st.last_run_ms = Some(built.manifest.created_at_ms);
                    st.last_backup_name = Some(filename.clone());
                    st.last_backup_sha256 = Some(built.sha256.clone());
                    st.last_offsite_status = Some(format!("error: {msg}"));
                    st.last_error = Some(msg.clone());
                    save_backup_state(data_dir, &st);
                    return Err(msg);
                }
            };
            let prefix = cfg.offsite.s3_prefix.trim().trim_matches('/');
            let zip_key = if prefix.is_empty() {
                filename.clone()
            } else {
                format!("{prefix}/{filename}")
            };
            let sha_key = format!("{zip_key}.sha256");
            let upload_res = s3_upload_file(
                &cfg.offsite,
                &zip_key,
                &archive_path,
                built.zip_len,
                &built.sha256,
                &creds,
                S3_MULTIPART_ABOVE,
                S3_PART_BYTES,
            )
            .and_then(|zip_url| {
                let _ = s3_put_object(
                    &cfg.offsite,
                    &sha_key,
                    "text/plain; charset=utf-8",
                    sha256_body.as_bytes(),
                    sha256_body.len() as u64,
                    &sha256_hex(sha256_body.as_bytes()),
                    &creds,
                )?;
                Ok(zip_url)
            });
            match upload_res {
                Ok(url) => Some(OffsiteSyncReport {
                    kind: "s3".to_string(),
                    ok: true,
                    target: url,
                    pruned: Vec::new(),
                    detail: "uploaded via AWS SigV4 PUT".to_string(),
                }),
                Err(e) => {
                    let mut st = load_backup_state(data_dir);
                    st.last_run_ms = Some(built.manifest.created_at_ms);
                    st.last_backup_name = Some(filename.clone());
                    st.last_backup_sha256 = Some(built.sha256.clone());
                    st.last_offsite_status = Some(format!("error: {e}"));
                    st.last_error = Some(e.clone());
                    save_backup_state(data_dir, &st);
                    return Err(format!("offsite S3 upload failed: {e}"));
                }
            }
        }
        _ => None,
    };

    let state = BackupRuntimeState {
        last_run_ms: Some(built.manifest.created_at_ms),
        last_backup_name: Some(filename.clone()),
        last_backup_sha256: Some(built.sha256.clone()),
        last_file_count: Some(built.manifest.file_count),
        last_zip_bytes: Some(built.zip_len),
        last_offsite_status: offsite_report.as_ref().map(|r| r.detail.clone()),
        last_error: None,
    };
    save_backup_state(data_dir, &state);

    Ok(BackupRunReport {
        filename,
        path: archive_path,
        sha256_path,
        sha256: built.sha256,
        manifest_sha256: built.manifest.manifest_sha256,
        file_count: built.manifest.file_count,
        total_bytes: built.manifest.total_bytes,
        zip_bytes: built.zip_len,
        created_at_utc: built.manifest.created_at_utc,
        created_at_ms: built.manifest.created_at_ms,
        pruned_local,
        offsite: offsite_report,
    })
}

// ---------------------------------------------------------------------------
// Atomic Verified Restore
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct RestoreSummary {
    pub archive_path: PathBuf,
    pub target_data_dir: PathBuf,
    pub archive_sha256: String,
    pub manifest_sha256: String,
    pub ergon_version: String,
    pub created_at_utc: String,
    pub restored_files: usize,
    pub total_bytes: u64,
    pub verified_on_disk: bool,
    pub pre_restore_snapshot: Option<String>,
}

impl RestoreSummary {
    pub fn to_json(&self) -> Value {
        json!({
            "ok": true,
            "archive": self.archive_path.to_string_lossy(),
            "data_dir": self.target_data_dir.to_string_lossy(),
            "archive_sha256": self.archive_sha256,
            "manifest_sha256": self.manifest_sha256,
            "ergon_version": self.ergon_version,
            "created_at_utc": self.created_at_utc,
            "restored_files": self.restored_files,
            "total_bytes": self.total_bytes,
            "verified_on_disk": self.verified_on_disk,
            "pre_restore_snapshot": self.pre_restore_snapshot,
        })
    }
}

fn dir_has_non_backup_content(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if left_in_place(&name) {
            continue;
        }
        return true;
    }
    false
}

/// Key files (see `is_key_material`) under `root`, as (relative path, bytes).
fn collect_key_material(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if ft.is_dir() && depth < 4 && !(depth == 0 && name == "backups") {
                walk(root, &entry.path(), depth + 1, out);
            } else if ft.is_file() && is_key_material(&name) && name != "setup-code.txt" {
                if let (Ok(rel), Ok(bytes)) =
                    (entry.path().strip_prefix(root), std::fs::read(entry.path()))
                {
                    out.push((rel.to_path_buf(), bytes));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, 0, &mut out);
    out
}

fn copy_dir_recursive_no_symlinks(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create dir '{}': {e}", dst.display()))?;
    for entry in std::fs::read_dir(src).map_err(|e| format!("read dir '{}': {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let ft = entry.file_type().map_err(|e| format!("file_type: {e}"))?;
        if ft.is_symlink() {
            continue;
        }
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive_no_symlinks(&s, &d)?;
        } else if ft.is_file() {
            std::fs::copy(&s, &d).map_err(|e| format!("copy '{}': {e}", s.display()))?;
        }
    }
    Ok(())
}

/// Writes `files` out of the archive under `into`, one piece in memory at a time, each checked
/// against its manifest SHA-256 as it goes and kept inside `into`.
fn extract_files<R: Read + Seek>(reader: &BackupZipReader<R>, files: &[BackupManifestFile], into: &Path) -> Result<(), String> {
    let root = std::fs::canonicalize(into).map_err(|e| format!("canonicalize staging dir: {e}"))?;
    for mf in files {
        validate_safe_rel_path(&mf.path)?;
        let dest = sandbox_path_resolving(&root, &mf.path, false)?;
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("create staged dir '{}': {e}", p.display()))?;
        }
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(&dest).map_err(|e| format!("write staged file '{}': {e}", mf.path))?,
        );
        let (size, sha) = reader.read_file(&mf.archive_path, &mf.path, |piece| {
            out.write_all(piece).map_err(|e| format!("write staged file '{}': {e}", mf.path))
        })?;
        out.flush().map_err(|e| format!("write staged file '{}': {e}", mf.path))?;
        if sha != mf.sha256 || size != mf.size_bytes {
            return Err(format!("SHA-256 verification failed during extraction for '{}'", mf.path));
        }
    }
    Ok(())
}

/// What a restore drill proved.
#[derive(Clone, Debug)]
pub struct DrillReport {
    pub restored_files: usize,
    pub restored_bytes: u64,
    pub archive_files: usize,
}

/// Restore drill: reads back every file in the backup, then runs the real restore (`restore_picked`,
/// the code a restore request runs, as the user the service runs as) on a sample of its files into
/// `scratch`, which first holds old data so the safety snapshot and the swap happen too. The sample is
/// the biggest file that fits in `budget` bytes (so a file cut in pieces is always tried) plus up to
/// `extra` more picked by `seed`. Cost is one read of the archive and a few files of disk, however big
/// the instance is. The caller deletes `scratch`, which belongs inside the data folder.
pub fn drill_restore(zip: &Path, scratch: &Path, extra: usize, seed: u64, budget: u64) -> Result<DrillReport, String> {
    std::fs::create_dir_all(scratch).map_err(|e| format!("create scratch folder '{}': {e}", scratch.display()))?;
    std::fs::write(scratch.join("drill-old-data.txt"), b"data the restore replaces")
        .map_err(|e| format!("write in scratch folder '{}': {e}", scratch.display()))?;
    let mut archive_files = 0;
    let done = restore_picked(zip, scratch, true, |m| {
        archive_files = m.files.len();
        let fits: Vec<usize> = (0..archive_files).filter(|&i| m.files[i].size_bytes <= budget).collect();
        let mut picked: HashSet<usize> = fits.iter().copied().collect();
        if fits.len() > extra + 1 {
            picked = fits.iter().copied().max_by_key(|&i| m.files[i].size_bytes).into_iter().collect();
            let mut x = seed | 1;
            while picked.len() < extra + 1 {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                picked.insert(fits[(x >> 33) as usize % fits.len()]);
            }
        }
        m.files = (0..archive_files).filter(|i| picked.contains(i)).map(|i| m.files[i].clone()).collect();
        m.total_bytes = m.files.iter().map(|f| f.size_bytes).sum();
    })?;
    Ok(DrillReport { restored_files: done.restored_files, restored_bytes: done.total_bytes, archive_files })
}

/// Validate `archive_path` (ZIP integrity, manifest SHA-256, member SHA-256,
/// zero path-traversal/symlinks), extract into a staging directory inside `target_data_dir`,
/// preserve a pre-restore safety snapshot if `target_data_dir` is non-empty,
/// swap into `target_data_dir`, and verify every restored file on disk.
pub fn restore_backup(
    archive_path: &Path,
    target_data_dir: &Path,
    force: bool,
) -> Result<RestoreSummary, String> {
    restore_picked(archive_path, target_data_dir, force, |_| {})
}

/// Moves the staged entries into `target`: the old ones go aside into `old_dir`, the staged ones take
/// their place, and every move is undone if one fails. Only renames inside `target`, so it works where
/// the data folder is a mount point or sits in a folder the service cannot write to. What `left_in_place`
/// names stays where it is.
fn swap_in(stage_dir: &Path, target: &Path, old_dir: &Path) -> std::io::Result<()> {
    let names = |dir: &Path, all: bool| -> std::io::Result<Vec<std::ffi::OsString>> {
        let mut v: Vec<_> = std::fs::read_dir(dir)?
            .flatten()
            .map(|e| e.file_name())
            .filter(|n| all || !left_in_place(&n.to_string_lossy()))
            .collect();
        v.sort();
        Ok(v)
    };
    let (old, new) = (names(target, false)?, names(stage_dir, true)?);
    std::fs::create_dir_all(old_dir)?;
    let (mut aside, mut placed) = (Vec::new(), Vec::new());
    let mut step = || -> std::io::Result<()> {
        for n in &old {
            std::fs::rename(target.join(n), old_dir.join(n))?;
            aside.push(n.clone());
        }
        for n in &new {
            std::fs::rename(stage_dir.join(n), target.join(n))?;
            placed.push(n.clone());
        }
        Ok(())
    };
    let moved = step();
    if moved.is_err() {
        for n in placed.iter().rev() {
            let _ = std::fs::rename(target.join(n), stage_dir.join(n));
        }
        for n in aside.iter().rev() {
            let _ = std::fs::rename(old_dir.join(n), target.join(n));
        }
    }
    moved
}

/// Last resort where renames are refused (a Windows folder held open): empty `target` of everything
/// but what `left_in_place` names (the staging folder is one), then copy the staged files in.
fn copy_over(stage_dir: &Path, target: &Path) -> Result<(), String> {
    for entry in std::fs::read_dir(target).map_err(|e| format!("read dir '{}': {e}", target.display()))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if left_in_place(&name) {
            continue;
        }
        let p = entry.path();
        if entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            let _ = std::fs::remove_dir_all(&p);
        } else {
            let _ = std::fs::remove_file(&p);
        }
    }
    copy_dir_recursive_no_symlinks(stage_dir, target)
}

/// The restore behind `restore_backup` and the weekly drill. `pick` may cut the manifest down to the files
/// to restore (the drill's sample); the restore, its checks and its summary then cover just those.
/// Staging and swapping happen inside `target_data_dir`, never beside it or by renaming it, so the service
/// needs write access to the data folder and nothing else.
fn restore_picked(
    archive_path: &Path,
    target_data_dir: &Path,
    force: bool,
    pick: impl FnOnce(&mut BackupManifest),
) -> Result<RestoreSummary, String> {
    // 1. Verify the whole archive BEFORE touching target_data_dir. Streamed:
    // members are read one at a time from disk, never the whole archive.
    let open_archive = || {
        std::fs::File::open(archive_path)
            .map(std::io::BufReader::new)
            .map_err(|e| format!("cannot read backup archive '{}': {e}", archive_path.display()))
    };
    let verification = verify_backup_archive(open_archive()?);
    if !verification.valid {
        return Err(format!(
            "backup archive failed verification (target untouched): {}",
            verification.errors.join("; ")
        ));
    }
    let mut manifest = verification
        .manifest
        .ok_or("verified archive missing parsed manifest")?;
    pick(&mut manifest);
    let reader = BackupZipReader::open(open_archive()?)?;

    // 2. Check non-empty target directory policy.
    let target_exists = target_data_dir.exists();
    let has_existing_data = target_exists && dir_has_non_backup_content(target_data_dir);
    if has_existing_data && !force {
        return Err(format!(
            "target data directory '{}' is not empty; pass --force to restore (a pre-restore safety snapshot will be preserved)",
            target_data_dir.display()
        ));
    }

    // 3. Prepare the staging directory inside the target (same volume => cheap renames, and no write
    // access needed to the folder around it: in the Docker image that folder is the root-owned `/`).
    let target_abs = if target_data_dir.is_absolute() {
        target_data_dir.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("current_dir: {e}"))?
            .join(target_data_dir)
    };
    std::fs::create_dir_all(&target_abs)
        .map_err(|e| format!("create data directory '{}': {e}", target_abs.display()))?;

    let now_ms = records::now_millis();
    let seq = BACKUP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let stage_dir = target_abs.join(format!(".ergon-restore-stage-{pid}-{now_ms}-{seq}"));
    let old_dir = target_abs.join(format!(".ergon-pre-restore-old-{pid}-{now_ms}-{seq}"));

    // RAII cleanup: the staging folder always goes; a target this call created goes too if it stays empty.
    struct DirCleanup(Vec<PathBuf>, Option<PathBuf>);
    impl Drop for DirCleanup {
        fn drop(&mut self) {
            for p in &self.0 {
                let _ = std::fs::remove_dir_all(p);
            }
            if let Some(ref p) = self.1 {
                let _ = std::fs::remove_dir(p);
            }
        }
    }
    let mut cleanup = DirCleanup(vec![stage_dir.clone()], (!target_exists).then(|| target_abs.clone()));
    std::fs::create_dir_all(&stage_dir).map_err(|e| format!("create staging directory: {e}"))?;

    // 4. Extract every verified manifest file into stage_dir with strict confinement.
    extract_files(&reader, &manifest.files, &stage_dir)?;

    // Verify every file inside stage_dir BEFORE swapping!
    if let Err(errs) = verify_data_dir_against_manifest(&stage_dir, &manifest) {
        return Err(format!(
            "staged restore verification failed (target untouched): {}",
            errs.join("; ")
        ));
    }

    // 5. Preserve a pre-restore safety snapshot if target_data_dir has existing data.
    let mut pre_restore_snapshot: Option<String> = None;
    if has_existing_data {
        let backups_dir = target_abs.join("backups");
        std::fs::create_dir_all(&backups_dir)
            .map_err(|e| format!("create pre-restore backups dir: {e}"))?;
        let (pre_name, pre_path) =
            pick_unique_backup_path(&backups_dir, records::now_millis(), "pre-restore");
        let pre = build_backup_archive(&target_abs, std::slice::from_ref(&backups_dir), &pre_path)
            .map_err(|e| format!("write pre-restore safety snapshot: {e}"))?;
        let pre_sha_path = PathBuf::from(format!("{}.sha256", pre_path.display()));
        let _ = atomic_write_bytes(
            &pre_sha_path,
            format!("{}  {pre_name}\n", pre.sha256).as_bytes(),
        );
        pre_restore_snapshot = Some(pre_name);
    }

    // Backups never contain vault keys, so keep the keys already on disk.
    let kept_keys = if target_exists { collect_key_material(&target_abs) } else { Vec::new() };

    // 6. Swap into target_data_dir (preserving existing backups/ directory).
    let swapped = swap_in(&stage_dir, &target_abs, &old_dir)
        .map_err(|e| format!("swap into '{}': {e}", target_abs.display()))
        .or_else(|e| {
            eprintln!("ergon: restore: {e}; copying the files in instead");
            copy_over(&stage_dir, &target_abs)
        });
    // Keys go back even when the swap failed half way: nothing else holds them.
    let keys_back = kept_keys.iter().try_for_each(|(rel, bytes)| {
        let dest = target_abs.join(rel);
        if dest.exists() {
            return Ok(());
        }
        atomic_write_bytes_with_mode(&dest, bytes, Some(0o600))
            .map_err(|e| format!("keep vault key '{}': {e}", rel.display()))
    });
    // The old files go only after a swap that worked; if an undo ever fails they stay here for a person to find.
    if swapped.is_ok() {
        let _ = std::fs::remove_dir_all(&old_dir);
    } else {
        let _ = std::fs::remove_dir(&old_dir);
    }
    swapped?;
    keys_back?;
    cleanup.1 = None;

    // 7. Post-restore verification of every file on disk inside target_data_dir!
    let verified_count = verify_data_dir_against_manifest(&target_abs, &manifest).map_err(|e| {
        format!(
            "post-restore disk verification failed: {}",
            e.join("; ")
        )
    })?;

    Ok(RestoreSummary {
        archive_path: archive_path.to_path_buf(),
        target_data_dir: target_abs,
        archive_sha256: verification.archive_sha256,
        manifest_sha256: manifest.manifest_sha256,
        ergon_version: manifest.ergon_version,
        created_at_utc: manifest.created_at_utc,
        restored_files: verified_count,
        total_bytes: manifest.total_bytes,
        verified_on_disk: true,
        pre_restore_snapshot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_backups_default_on_and_an_admin_off_sticks() {
        let dir = std::env::temp_dir().join(format!("ergon-backup-default-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fresh = load_backup_config(&dir);
        assert!(fresh.enabled);
        assert!(is_scheduled_backup_due(&fresh, &BackupRuntimeState::default(), 1));
        std::fs::write(dir.join(BACKUP_CONFIG_FILE), r#"{"enabled": false}"#).unwrap();
        assert!(!load_backup_config(&dir).enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sigv4_produces_valid_aws4_authorization_header() {
        let demo_access = concat!("AKIA", "IOSFODNN7EXAMPLE");
        let demo_secret = concat!("wJalrXUtnFEMI/", "K7MDENG/bPxRfiCYEXAMPLEKEY");
        let creds = S3Credentials {
            access_key: demo_access.to_string(),
            secret_key: demo_secret.to_string(),
            session_token: None,
        };
        let body = b"ergon backup payload";
        let req = build_sigv4_s3_put(
            Some("http://127.0.0.1:18999"),
            "backups-bucket",
            "us-east-1",
            "ergon-backups/test.zip",
            true,
            &sha256_hex(body),
            &creds,
            1_700_000_000_000,
        )
        .unwrap();
        assert_eq!(
            req.url,
            "http://127.0.0.1:18999/backups-bucket/ergon-backups/test.zip"
        );
        assert_eq!(req.host, "127.0.0.1:18999");
        assert_eq!(req.amz_date, "20231114T221320Z");
        let expected_prefix = format!(
            "AWS4-HMAC-SHA256 Credential={demo_access}/20231114/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        );
        assert!(req.authorization.starts_with(&expected_prefix));
        let sig = req.authorization.rsplit("Signature=").next().unwrap();
        assert_eq!(sig.len(), 64);
        assert!(sig.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn validate_safe_rel_path_blocks_traversal_and_drive_prefixes() {
        assert!(validate_safe_rel_path("workspace/report.md").is_ok());
        assert!(validate_safe_rel_path("data/people/alice/memory.md").is_ok());
        assert!(validate_safe_rel_path("../escape.txt").is_err());
        assert!(validate_safe_rel_path("data/../../escape.txt").is_err());
        assert!(validate_safe_rel_path("/etc/passwd").is_err());
        assert!(validate_safe_rel_path("..\\escape.txt").is_err());
        assert!(validate_safe_rel_path("C:escape.txt").is_err());
        assert!(validate_safe_rel_path("a\0b.txt").is_err());
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "ergon-backup-unit-{tag}-{}-{}",
            std::process::id(),
            BACKUP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn zip64_records_round_trip_through_reader() {
        // Force ZIP64 for every offset and the end record; real archives switch at 4 GiB.
        let mut w = BackupZipWriter::new(std::io::Cursor::new(Vec::new()), 1_700_000_000_000);
        w.zip64_from = 0;
        w.add("data/a.txt", b"alpha alpha alpha alpha").unwrap();
        w.add("data/b.bin", &[7u8; 3]).unwrap();
        let bytes = w.finish().unwrap().into_inner();
        assert!(bytes.windows(4).any(|x| x == 0x0606_4b50u32.to_le_bytes()));
        assert!(bytes.windows(4).any(|x| x == 0x0706_4b50u32.to_le_bytes()));
        let r = BackupZipReader::open(std::io::Cursor::new(&bytes)).unwrap();
        assert_eq!(r.entries.len(), 2);
        assert_eq!(r.entries[1].local_offset, r.entries[0].comp_size + 30 + 10);
        assert_eq!(r.read_entry(&r.entries[0]).unwrap(), b"alpha alpha alpha alpha");
        assert_eq!(r.read_entry(&r.entries[1]).unwrap(), vec![7u8; 3]);
    }

    #[test]
    fn a_rewrite_drops_and_changes_files_keeps_the_date_and_leaves_the_original_if_it_cannot_finish() {
        let root = scratch("rewrite");
        let data = root.join("data");
        std::fs::create_dir_all(data.join("people/lee")).unwrap();
        std::fs::write(data.join("people/lee/a.txt"), "lee's").unwrap();
        std::fs::write(data.join("notes.json"), "[\"Lee\"]").unwrap();
        std::fs::write(data.join("keep.txt"), "kept").unwrap();
        let zip = root.join("ergon-backup-20260101-000000-000Z.zip");
        build_backup_archive(&data, &[], &zip).unwrap();
        let made = read_manifest_json(&zip).unwrap();
        rewrite_backup(&zip, &|rel, bytes| match rel {
            r if r.starts_with("people/lee/") => None,
            "notes.json" => Some(b"[\"a former team member\"]".to_vec()),
            _ => Some(bytes),
        })
        .unwrap();
        let (check, now) = (verify_backup_archive_path(&zip), read_manifest_json(&zip).unwrap());
        assert!(check.valid, "{:?}", check.errors);
        assert_eq!(now["file_count"], 2);
        assert_eq!(now["created_at_ms"], made["created_at_ms"], "it keeps its date");
        assert_eq!(backup_sha256(&zip).unwrap(), check.archive_sha256, "the checksum file is renewed");
        assert!(backups_holding(&root, "people/lee/").is_empty());
        // Not a backup: refused, and the file is as it was.
        let junk = root.join("ergon-backup-20260101-000001-000Z.zip");
        std::fs::write(&junk, b"not a zip").unwrap();
        assert!(rewrite_backup(&junk, &|_, b| Some(b)).is_err());
        assert_eq!(std::fs::read(&junk).unwrap(), b"not a zip");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_build_leaves_no_archive_and_crash_temps_are_swept() {
        let root = scratch("crash");
        let data = root.join("data");
        let out = root.join("out");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(data.join("ok.txt"), "fine").unwrap();
        // A folder where the archive must be renamed in: the build fails at its very last step.
        let dest = out.join("ergon-backup-20260101-000000-000Z.zip");
        std::fs::create_dir_all(dest.join("in-the-way")).unwrap();
        assert!(build_backup_archive(&data, &[], &dest).is_err());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 1, "temp file left behind");
        std::fs::remove_dir_all(&dest).unwrap();

        // What a kill -9 leaves: a stale temp from a dead run, plus one from a live run.
        let stale = out.join(format!("{TEMP_PREFIX}1-1-ergon-backup-x.zip.part"));
        let old_style = out.join(".ergon-backup-x.zip.ergon-3.tmp");
        let live = out.join(format!("{TEMP_PREFIX}2-2-ergon-backup-y.zip.part"));
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        for p in [&stale, &old_style] {
            std::fs::File::create(p).unwrap().set_modified(long_ago).unwrap();
        }
        std::fs::write(&live, b"PK\x03\x04 in progress").unwrap();
        assert!(list_backups(&out).is_empty());
        assert!(prune_backups_in_dir(&out, 1).is_empty());

        build_backup_archive(&data, &[], &dest).unwrap();
        assert!(!stale.exists() && !old_style.exists());
        assert!(live.exists(), "a fresh temp may belong to a running backup");
        assert_eq!(list_backups(&out).len(), 1);
        assert!(verify_backup_archive_path(&dest).valid);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn downloaded_models_are_not_backed_up_but_company_files_are() {
        let root = scratch("models");
        let data = root.join("data");
        for (dir, name) in [("models/embed", "model.safetensors"), ("voice/models", "model.onnx"), ("company", "notes.md")] {
            std::fs::create_dir_all(data.join(dir)).unwrap();
            std::fs::write(data.join(dir).join(name), "x").unwrap();
        }
        let built = build_backup_archive(&data, &[], &root.join("ergon-backup-20260101-000000-000Z.zip")).unwrap();
        let paths: Vec<&str> = built.manifest.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.iter().any(|p| p.ends_with("notes.md")) && !paths.iter().any(|p| p.contains("models")), "{paths:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn key_material_never_enters_a_backup_archive() {
        // Ed25519 identity private keys, the TLS private key and TOTP secrets sit beside the
        // vault key: a backup (which may be uploaded unencrypted) must hold none of them.
        let files = [
            (".vault.key", b"vault".to_vec()),
            ("hub_identity.json", b"hub".to_vec()),
            ("node_identity.json", b"node".to_vec()),
            ("auth_two_step.json", b"totp".to_vec()),
            ("tls/key.pem", b"tls".to_vec()),
            ("tls/cert.pem", b"cert".to_vec()),
            ("workspace/notes.md", b"alpha".to_vec()),
        ];
        let (root, data) = data_dir_with(&files);
        let dest = root.join("b.zip");
        let built = build_backup_archive(&data, &[], &dest).unwrap();
        let paths: Vec<&str> = built.manifest.files.iter().map(|f| f.path.as_str()).collect();
        for secret in [".vault.key", "hub_identity.json", "node_identity.json", "auth_two_step.json", "tls/key.pem"] {
            assert!(!paths.iter().any(|p| *p == secret), "{secret} in backup manifest: {paths:?}");
        }
        assert!(paths.iter().any(|p| *p == "workspace/notes.md"), "{paths:?}");
        assert!(paths.iter().any(|p| *p == "tls/cert.pem"), "the public certificate is not key material: {paths:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn noise(len: usize, seed: u8) -> Vec<u8> {
        (0..len).map(|i| (i as u32).wrapping_mul(2_654_435_761).rotate_left(seed as u32) as u8 ^ seed).collect()
    }

    fn data_dir_with(files: &[(&str, Vec<u8>)]) -> (PathBuf, PathBuf) {
        let root = scratch("pieces");
        let data = root.join("data");
        for (rel, bytes) in files {
            let p = data.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, bytes).unwrap();
        }
        (root, data)
    }

    #[test]
    fn files_over_the_piece_size_are_cut_in_pieces_and_restore_whole() {
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("empty.bin", vec![]),
            ("exact.bin", noise(1000, 1)),
            ("over.bin", noise(1001, 2)),
            ("twice.bin", noise(2000, 3)),
            ("deep/dir/many.bin", noise(3500, 4)),
            ("small.txt", b"hello".to_vec()),
        ];
        let (root, data) = data_dir_with(&files);
        let dest = root.join("b.zip");
        build_backup_archive_in_pieces(&data, &[], &dest, 1000).unwrap();
        let v = verify_backup_archive_path(&dest);
        assert!(v.valid, "{:?}", v.errors);

        let r = BackupZipReader::open(std::fs::File::open(&dest).unwrap()).unwrap();
        let has = |n: &str| r.by_name.contains_key(n);
        assert!(has("data/exact.bin") && !has("chunks/exact.bin/000001"), "a file of exactly one piece gets no empty second piece");
        assert!(has("chunks/over.bin/000001") && !has("chunks/over.bin/000002"));
        assert!(has("chunks/twice.bin/000001") && !has("chunks/twice.bin/000002"));
        assert!(has("chunks/deep/dir/many.bin/000003") && !has("chunks/deep/dir/many.bin/000004"));
        assert!(!has("chunks/small.txt/000001") && !has("chunks/empty.bin/000001"));

        let restored = root.join("restored");
        let sum = restore_backup(&dest, &restored, false).unwrap();
        assert_eq!(sum.restored_files, files.len());
        for (rel, bytes) in &files {
            assert_eq!(&std::fs::read(restored.join(rel)).unwrap(), bytes, "{rel} came back different");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_or_missing_piece_never_restores() {
        let (root, data) = data_dir_with(&[("big.bin", noise(3500, 9))]);
        let dest = root.join("b.zip");
        build_backup_archive_in_pieces(&data, &[], &dest, 1000).unwrap();

        // One byte flipped inside the second piece.
        let r = BackupZipReader::open(std::fs::File::open(&dest).unwrap()).unwrap();
        let e = &r.entries[r.by_name["chunks/big.bin/000001"]];
        let at = (e.local_offset + 30 + e.name.len() as u64 + e.comp_size / 2) as usize;
        let mut bytes = std::fs::read(&dest).unwrap();
        bytes[at] ^= 0xFF;
        let damaged = root.join("damaged.zip");
        std::fs::write(&damaged, &bytes).unwrap();
        let v = verify_backup_archive_path(&damaged);
        assert!(!v.valid && v.errors.iter().any(|e| e.contains("chunks/big.bin/000001")), "{:?}", v.errors);
        let target = root.join("target");
        let err = restore_backup(&damaged, &target, false).unwrap_err();
        assert!(err.contains("failed verification") && !target.exists(), "{err}");

        // The second piece left out, the third kept: the file is short and the third piece is an orphan.
        let whole = noise(3500, 9);
        let mut w = BackupZipWriter::new(std::io::Cursor::new(Vec::new()), 1_700_000_000_000);
        w.add("data/big.bin", &whole[..1000]).unwrap();
        w.add("chunks/big.bin/000002", &whole[2000..3000]).unwrap();
        w.add("chunks/big.bin/000003", &whole[3000..]).unwrap();
        let mut m = BackupManifest {
            schema: BACKUP_MANIFEST_SCHEMA.into(),
            ergon_version: "t".into(),
            created_at_utc: "t".into(),
            created_at_ms: 1,
            file_count: 1,
            total_bytes: 3500,
            files: vec![BackupManifestFile { path: "big.bin".into(), archive_path: "data/big.bin".into(), size_bytes: 3500, sha256: sha256_hex(&whole) }],
            manifest_sha256: String::new(),
        };
        m.manifest_sha256 = m.compute_digest();
        w.add(BACKUP_MANIFEST_NAME, &serde_json::to_vec(&m.to_json()).unwrap()).unwrap();
        let v = verify_backup_archive(std::io::Cursor::new(w.finish().unwrap().into_inner()));
        let all = v.errors.join(" | ");
        assert!(!v.valid && all.contains("byte size mismatch") && all.contains("unmanifested entry 'chunks/big.bin/000002'"), "{all}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn restore_drill_restores_a_sample_and_notices_a_damaged_backup() {
        let mut files: Vec<(String, Vec<u8>)> = (0..40).map(|i| (format!("p{}/f{i}.txt", i % 4), noise(100 + i, i as u8))).collect();
        files.push(("workspace/big.bin".into(), noise(4500, 7)));
        let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(a, b)| (a.as_str(), b.clone())).collect();
        let (root, data) = data_dir_with(&refs);
        let dest = root.join("b.zip");
        build_backup_archive_in_pieces(&data, &[], &dest, 1000).unwrap();

        let scratch_dir = root.join("drill");
        let rep = drill_restore(&dest, &scratch_dir, 5, 42, u64::MAX).unwrap();
        assert_eq!((rep.restored_files, rep.archive_files), (6, 41));
        assert_eq!(std::fs::read(scratch_dir.join("workspace/big.bin")).unwrap(), noise(4500, 7), "the piece-cut file is always in the sample");
        assert!(rep.restored_bytes >= 4500 && std::fs::read_dir(scratch_dir.join("p0")).unwrap().count() < 10, "a sample, not everything");
        assert!(!scratch_dir.join("drill-old-data.txt").exists(), "the old data was swapped out, as in a real restore");
        let safety = std::fs::read_dir(scratch_dir.join("backups")).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("pre-restore"));
        assert!(safety, "the drill took the safety snapshot a real restore takes");
        assert!(std::fs::read_dir(&scratch_dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".ergon-")), "no work folders left");

        // A budget below the big file's size leaves it out; a sample as big as the archive restores everything.
        let _ = std::fs::remove_dir_all(&scratch_dir);
        let rep = drill_restore(&dest, &scratch_dir, 5, 43, 1000).unwrap();
        assert_eq!(rep.restored_files, 6);
        assert!(!scratch_dir.join("workspace/big.bin").exists());
        let _ = std::fs::remove_dir_all(&scratch_dir);
        assert_eq!(drill_restore(&dest, &scratch_dir, 100, 1, u64::MAX).unwrap().restored_files, 41);

        let mut bytes = std::fs::read(&dest).unwrap();
        bytes[100] ^= 0xFF;
        std::fs::write(&dest, bytes).unwrap();
        let _ = std::fs::remove_dir_all(&scratch_dir);
        assert!(drill_restore(&dest, &scratch_dir, 5, 42, u64::MAX).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    fn swap_dirs(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("ergon-swap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (target, stage) = (root.join("data"), root.join("data/.ergon-restore-stage-1"));
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::create_dir_all(target.join("backups")).unwrap();
        std::fs::write(target.join("backups/b.zip"), "backup").unwrap();
        std::fs::write(target.join(".vault.key"), "key").unwrap();
        (root, target, stage)
    }

    #[test]
    fn restoring_into_a_new_folder_creates_it_and_leaves_no_work_folders() {
        let (root, data) = data_dir_with(&[("workspace/a.txt", b"alpha".to_vec())]);
        let dest = root.join("b.zip");
        build_backup_archive(&data, &[], &dest).unwrap();
        let fresh = root.join("not-there-yet/data");
        let done = restore_backup(&dest, &fresh, false).unwrap();
        assert!(done.verified_on_disk && done.pre_restore_snapshot.is_none());
        assert_eq!(std::fs::read(fresh.join("workspace/a.txt")).unwrap(), b"alpha");
        assert_eq!(std::fs::read_dir(&fresh).unwrap().count(), 1, "only the restored files");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_restore_leaves_the_downloaded_folders_the_backup_never_holds() {
        // Backups skip these (they can be downloaded again), so a restore must not delete them.
        let kept = ["voice/models/model.onnx", "models/embed/model.safetensors", "ocr/engine.bin", "update-check/copy.txt"];
        let (root, data) = data_dir_with(&[("workspace/a.txt", b"alpha".to_vec())]);
        let dest = root.join("b.zip");
        build_backup_archive(&data, &[], &dest).unwrap();
        for rel in kept {
            std::fs::create_dir_all(data.join(rel).parent().unwrap()).unwrap();
            std::fs::write(data.join(rel), "big download").unwrap();
        }
        std::fs::write(data.join("workspace/a.txt"), "damaged").unwrap();
        restore_backup(&dest, &data, true).unwrap();
        assert_eq!(std::fs::read(data.join("workspace/a.txt")).unwrap(), b"alpha");
        for rel in kept {
            assert!(data.join(rel).is_file(), "{rel} was deleted by the restore");
        }
        assert!(!dir_has_non_backup_content(&root.join("only-downloads")), "no folder is no data");
        std::fs::create_dir_all(root.join("only-downloads/voice")).unwrap();
        assert!(!dir_has_non_backup_content(&root.join("only-downloads")), "downloads alone are not data worth a safety snapshot");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn a_swap_that_cannot_finish_puts_the_old_files_back() {
        use std::os::unix::fs::PermissionsExt;
        if unsafe { libc::geteuid() } == 0 {
            return; // root ignores folder permissions; CI runs this as a normal user
        }
        let (root, target, stage) = swap_dirs("undo");
        std::fs::write(target.join("a.txt"), "old a").unwrap();
        std::fs::create_dir_all(target.join("z")).unwrap();
        std::fs::write(target.join("z/inner.txt"), "old z").unwrap();
        std::fs::write(stage.join("a.txt"), "new a").unwrap();
        std::fs::write(stage.join("b.txt"), "new b").unwrap();
        // A folder that cannot be moved to a new parent stops the swap after `a.txt` has already gone aside.
        std::fs::set_permissions(target.join("z"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let swapped = swap_in(&stage, &target, &target.join(".ergon-pre-restore-old-1"));
        std::fs::set_permissions(target.join("z"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(swapped.is_err());
        assert_eq!(std::fs::read_to_string(target.join("a.txt")).unwrap(), "old a");
        assert_eq!(std::fs::read_to_string(target.join("z/inner.txt")).unwrap(), "old z");
        assert!(!target.join("b.txt").exists());
        assert_eq!(std::fs::read_to_string(stage.join("b.txt")).unwrap(), "new b", "the staged files are still staged");
        assert_eq!(std::fs::read_to_string(target.join("backups/b.zip")).unwrap(), "backup");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn copying_in_keeps_the_staging_folder_backups_and_keys() {
        // Where renames are refused the staged files are copied in. The staging folder sits inside the
        // data folder, so emptying the data folder must not empty it too (the whole restore would be lost).
        let (root, target, stage) = swap_dirs("copy");
        std::fs::write(target.join("old.txt"), "old").unwrap();
        std::fs::create_dir_all(target.join("olddir")).unwrap();
        std::fs::write(target.join("olddir/x.txt"), "old x").unwrap();
        std::fs::create_dir_all(stage.join("sub")).unwrap();
        std::fs::write(stage.join("sub/new.txt"), "new").unwrap();
        copy_over(&stage, &target).unwrap();
        assert_eq!(std::fs::read_to_string(target.join("sub/new.txt")).unwrap(), "new");
        assert!(!target.join("old.txt").exists() && !target.join("olddir").exists());
        assert!(stage.join("sub/new.txt").is_file(), "the staging folder survives until the restore is done");
        assert_eq!(std::fs::read_to_string(target.join("backups/b.zip")).unwrap(), "backup");
        assert_eq!(std::fs::read_to_string(target.join(".vault.key")).unwrap(), "key");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Loopback S3 stand-in: records each request and reassembles parts.
    fn fake_s3(fail_complete: bool) -> (String, std::sync::Arc<std::sync::Mutex<Vec<(String, String, Vec<u8>)>>>) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let mut it = line.split_whitespace();
                let (method, target) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string());
                let mut len = 0usize;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() { break; }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap(); }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let (status, etag, reply) = match method.as_str() {
                    "POST" if target.contains("uploads") => (200, String::new(), "<InitiateMultipartUploadResult><UploadId>up-1</UploadId></InitiateMultipartUploadResult>".to_string()),
                    "PUT" => (200, format!("\"etag-{}\"", log.lock().unwrap().len()), String::new()),
                    "POST" if fail_complete => (200, String::new(), "<Error><Code>InvalidPart</Code></Error>".to_string()),
                    _ => (200, String::new(), "<CompleteMultipartUploadResult/>".to_string()),
                };
                log.lock().unwrap().push((method, target, body));
                let mut out = stream;
                let _ = write!(out, "HTTP/1.1 {status} OK\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (addr, seen)
    }

    #[test]
    fn large_offsite_upload_goes_in_parts_and_a_failed_one_is_aborted() {
        let dir = std::env::temp_dir().join(format!("ergon-s3-multipart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.zip");
        let data: Vec<u8> = (0..2500u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let creds = S3Credentials { access_key: "k".into(), secret_key: "s".into(), session_token: None };
        let sha = sha256_hex(&data);

        let (ep, seen) = fake_s3(false);
        let offsite = BackupOffsiteConfig { kind: "s3".into(), s3_endpoint: Some(ep), s3_bucket: Some("b".into()), ..Default::default() };
        let url = s3_upload_file(&offsite, "x/a.zip", &path, data.len() as u64, &sha, &creds, 1000, 1000).unwrap();
        assert!(url.ends_with("/b/x/a.zip"));
        let log = seen.lock().unwrap();
        let parts: Vec<_> = log.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|(_, t, _)| t.contains("uploadId=up-1")));
        assert_eq!(parts.iter().flat_map(|(_, _, b)| b.clone()).collect::<Vec<_>>(), data);
        let done = String::from_utf8(log.last().unwrap().2.clone()).unwrap();
        assert!(done.contains("<PartNumber>3</PartNumber>") && done.contains("etag-"));
        drop(log);

        let (ep, seen) = fake_s3(false);
        let offsite_small = BackupOffsiteConfig { s3_endpoint: Some(ep), ..offsite.clone() };
        s3_upload_file(&offsite_small, "x/a.zip", &path, data.len() as u64, &sha, &creds, 4000, 1000).unwrap();
        assert_eq!(seen.lock().unwrap().iter().map(|(m, _, _)| m.as_str()).collect::<Vec<_>>(), ["PUT"]);

        let (ep, seen) = fake_s3(true);
        let offsite_bad = BackupOffsiteConfig { s3_endpoint: Some(ep), ..offsite };
        let err = s3_upload_file(&offsite_bad, "x/a.zip", &path, data.len() as u64, &sha, &creds, 1000, 1000).unwrap_err();
        assert!(err.contains("InvalidPart"), "{err}");
        let log = seen.lock().unwrap();
        assert_eq!(log.last().map(|(m, t, _)| (m.as_str(), t.contains("uploadId=up-1"))), Some(("DELETE", true)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
