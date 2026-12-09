//! Self-update from this project's GitHub releases.
//!
//! What it does, in order: ask `releases/latest` of the project's repository
//! for the newest published (not draft, not pre-release) version; if it is
//! newer than the running one and has an asset for this platform
//! (`<bin>-<target>[.exe]`), tell the user. Applying an update downloads that
//! asset, checks its SHA-256 against the release's signed `SHA256SUMS`, runs the new
//! file with `--version` to prove it is the expected build, and only then
//! replaces the running executable (atomically on Unix; by renaming the old
//! file aside on Windows). The new version runs after a restart.
//!
//! The program being replaced is kept beside it as `<name>.prev`. The new
//! version is on trial until it answers its own health check; one that crashes
//! while starting, or never answers, is swapped back (see "keeping the previous
//! program" below).
//!
//! Safety rules: nothing is fetched when the mode is `off`; the API base must be
//! https (plain http is allowed for a loopback address only, so tests can use a
//! local server); a download is size-capped and must match its declared size;
//! a cargo-built (`target/`) binary is never replaced unless told to; a failed
//! step leaves the installed executable untouched.
//!
//! Environment (prefix is the app's name in capitals, here `ERGON`):
//!   `<PREFIX>_UPDATE_MODE`  `notify` (default: check and tell), `auto` (also
//!                           download and replace, restart still needed), `off`
//!   `<PREFIX>_UPDATE_REPO`  `owner/name` of the GitHub repository
//!   `<PREFIX>_UPDATE_API`   API base, default `https://api.github.com`
//!   `<PREFIX>_UPDATE_DEV`   `1` allows replacing a cargo-built binary (tests)
//!   `<PREFIX>_UPDATE_ALLOW_UNSIGNED`  `1` skips the signature check, but only when
//!                           `<PREFIX>_UPDATE_API` is not the real GitHub API (tests, private mirrors)
//!
//! Signature: `SHA256SUMS` must come with `SHA256SUMS.sigstore.json`, a Sigstore bundle
//! made by the repository's own release workflow on GitHub Actions (keyless, see
//! `sigstore.rs`). An update without one, or whose bundle does not verify, is refused.

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::{DigitallySignedStruct, SignatureScheme};
use rustls_pki_types::{CertificateDer, ServerName, UnixTime};
use crate::update_replay::Outcome;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_API: &str = "https://api.github.com";
/// The OIDC issuer of GitHub Actions, which signs releases (see `install`).
const RELEASE_ISSUER: &str = "https://token.actions.githubusercontent.com";

/// The public release: the employee edition only.
pub const PUBLIC_REPO: &str = "cayleb-james2008/ergon";
/// The private release that carries the management edition.
pub const MANAGEMENT_REPO: &str = "cayleb-james2008/ergon-management";

/// Where this build looks for updates by default: a management build must follow the
/// management release, never the public (employee) one.
pub fn default_repo() -> &'static str {
    if cfg!(feature = "management") {
        MANAGEMENT_REPO
    } else {
        PUBLIC_REPO
    }
}

/// True when `repo` would replace a management build with the employee edition.
pub fn crosses_edition(repo: &str, management_build: bool) -> bool {
    management_build && repo.trim().eq_ignore_ascii_case(PUBLIC_REPO)
}

impl Updater {
    fn would_cross_edition(&self) -> bool {
        crosses_edition(&self.cfg.repo, cfg!(feature = "management"))
    }
}

const CROSS_EDITION_MSG: &str = "this is the management edition; it will not look for or install updates from the public employee release. Point ERGON_UPDATE_REPO at your management release repository, or reinstall from the management installer";
const MAX_REDIRECTS: usize = 5;
const MAX_ASSET_BYTES: u64 = 300 * 1024 * 1024;
const MAX_JSON_BYTES: u64 = 2 * 1024 * 1024;
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// While a newer version waits for a quiet hour, look again this often.
const WAIT_FOR_QUIET: Duration = Duration::from_secs(3600);
/// Where a held version is kept, so a restart does not forget it.
const HELD_FILE: &str = "update_held.json";
const FIRST_CHECK_AFTER: Duration = Duration::from_secs(30);

/// The version held back after a trial on the company's own work, and the plain line that says why.
pub fn held_on_disk(data_dir: &Path) -> Option<(String, String)> {
    let kept: Value = std::fs::read(data_dir.join(HELD_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok())?;
    Some((kept["version"].as_str()?.to_string(), kept["line"].as_str()?.to_string()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Off,
    Notify,
    Auto,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" | "no" => Mode::Off,
            "auto" | "apply" => Mode::Auto,
            _ => Mode::Notify,
        }
    }
    pub fn parse_strict(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Mode::Off),
            "notify" => Some(Mode::Notify),
            "auto" => Some(Mode::Auto),
            _ => None,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Notify => "notify",
            Mode::Auto => "auto",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Executable name, for example `ergon`; asset names start with it.
    pub bin: &'static str,
    /// Version of the running build (`CARGO_PKG_VERSION`).
    pub current: &'static str,
    /// `owner/name`.
    pub repo: String,
    /// API base, no trailing slash.
    pub api: String,
    pub mode: Mode,
    /// Path of the running executable, captured at start (it is unlinked from
    /// its inode when replaced, so it cannot be asked for later).
    pub exe: PathBuf,
    pub allow_dev: bool,
    /// Whether this process may replace its own executable at all (false when
    /// it is shared by several people behind a gate).
    pub may_apply: bool,
    /// Install releases without a Sigstore signature; honoured only for a non-default API.
    pub allow_unsigned: bool,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub notes: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: Option<u64>,
    pub sums_url: Option<String>,
    pub sums_bundle_url: Option<String>,
    pub digest: Option<String>,
}

#[derive(Debug)]
struct State {
    mode: Mode,
    checked_at: Option<u64>,
    latest: Option<Release>,
    error: Option<String>,
    /// Version staged on disk, waiting for a restart.
    applied: Option<String>,
    /// How the project's own real-AI check last ended on main (passed, when), if the repository has one.
    ai_check: Option<(bool, String)>,
    /// A new version being tried on the company's recent work: (tasks done, tasks in all).
    checking: Option<(usize, usize)>,
    /// A newer version that was tried on the company's recent work and not installed: (version, one plain line).
    held: Option<(String, String)>,
    /// How the version that was last installed did on that trial.
    tried: Option<String>,
    /// What the last trial of a version came to, for the page: tasks tried, worse, same on both, seconds, model calls and tokens.
    trial: Option<Value>,
}

pub struct Updater {
    pub cfg: Config,
    mode_path: Option<PathBuf>,
    /// The company's folder and live AI line, for trying a new version on its recent work. Unset in tests and tools.
    home: Mutex<Option<(PathBuf, Arc<Mutex<crate::server::LiveModelConfig>>)>>,
    state: Mutex<State>,
    /// Held for a whole apply (download, prove, swap): two callers never race on the staging file.
    apply_lock: Mutex<()>,
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `v1.2.3` or `1.2.3`. Anything else (pre-release suffixes included) is not
/// a release this updater will move to.
pub fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let t = tag.trim().trim_start_matches('v');
    let mut it = t.split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    let c = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// The Rust target this binary was built for, as release assets are named.
pub fn target() -> &'static str {
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "x86_64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        "aarch64-unknown-linux-gnu"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "aarch64-apple-darwin"
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        "x86_64-apple-darwin"
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        "x86_64-pc-windows-msvc"
    } else {
        "unsupported"
    }
}

pub fn asset_name(bin: &str) -> String {
    let ext = if cfg!(windows) { ".exe" } else { "" };
    format!("{bin}-{}{ext}", target())
}

/// A URL this updater may fetch: https, or http to a loopback address.
pub fn url_allowed(url: &str) -> bool {
    let rest = if let Some(r) = url.strip_prefix("https://") {
        r
    } else if let Some(r) = url.strip_prefix("http://") {
        let host = r.split(['/', ':']).next().unwrap_or("");
        return matches!(host, "127.0.0.1" | "localhost" | "[::1]");
    } else {
        return false;
    };
    !rest.is_empty() && !rest.starts_with('/')
}

/// The host part of an http(s) URL, lowercased, without port or credentials.
fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or("");
    let auth = rest.split(['/', '?', '#']).next().unwrap_or("");
    let auth = auth.rsplit('@').next().unwrap_or("");
    let host = if let Some(r) = auth.strip_prefix('[') { format!("[{}]", r.split(']').next().unwrap_or("")) } else { auth.split(':').next().unwrap_or("").to_string() };
    host.to_ascii_lowercase()
}

/// Hosts a real GitHub release may be served from: github.com itself, its API,
/// and the CDN that stores release assets.
pub fn github_host(url: &str) -> bool {
    let h = host_of(url);
    h == "github.com" || h == "githubusercontent.com" || h.ends_with(".github.com") || h.ends_with(".githubusercontent.com")
}

/// The newest finished run of the project's real-AI check (`real-model.yml` on main): `(passed, when it ended)`.
/// A run that failed or timed out is red. One that "passed" in under two minutes only skipped itself (the
/// three-hour limit, no key), so it says nothing; neither does a cancelled one.
fn parse_ai_check(v: &Value) -> Option<(bool, String)> {
    v["workflow_runs"].as_array()?.iter().find_map(|r| {
        let at = |k: &str| r[k].as_str().and_then(crate::sigstore::rfc3339_secs);
        let long = at("updated_at")?.saturating_sub(at("run_started_at")?) > 120;
        let passed = match r["conclusion"].as_str()? {
            "success" if long => true,
            "failure" | "timed_out" => false,
            _ => return None,
        };
        Some((passed, r["updated_at"].as_str()?.to_string()))
    })
}

/// Turns the `releases/latest` JSON into a `Release` for this platform.
pub fn parse_release(v: &Value, bin: &str) -> Result<Release, String> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Err("the newest release is a draft or pre-release".to_string());
    }
    let tag = v["tag_name"].as_str().ok_or("release has no tag_name")?;
    parse_version(tag).ok_or_else(|| format!("release tag '{tag}' is not a plain version"))?;
    let version = tag.trim_start_matches('v').to_string();
    let want = asset_name(bin);
    let assets = v["assets"].as_array().ok_or("release has no assets")?;
    let find = |name: &str| assets.iter().find(|a| a["name"].as_str() == Some(name));
    let asset = find(&want).ok_or_else(|| format!("release {version} has no build for this platform ({want})"))?;
    let asset_url = asset["browser_download_url"]
        .as_str()
        .ok_or("asset has no download url")?
        .to_string();
    let sums_url = find("SHA256SUMS").and_then(|a| a["browser_download_url"].as_str()).map(|s| s.to_string());
    let sums_bundle_url = find("SHA256SUMS.sigstore.json").and_then(|a| a["browser_download_url"].as_str()).map(|s| s.to_string());
    let digest = asset["digest"]
        .as_str()
        .and_then(|d| d.strip_prefix("sha256:"))
        .map(|d| d.to_ascii_lowercase());
    Ok(Release {
        version,
        // the page puts this in a link: only a web address may become one (never javascript:, data:, file:)
        url: v["html_url"]
            .as_str()
            .filter(|u| {
                let u = u.to_ascii_lowercase();
                u.starts_with("https://") || u.starts_with("http://")
            })
            .unwrap_or("")
            .to_string(),
        notes: v["body"].as_str().unwrap_or("").chars().take(4000).collect(),
        asset_name: want,
        asset_url,
        asset_size: asset["size"].as_u64(),
        sums_url,
        sums_bundle_url,
        digest,
    })
}

/// The expected hash of `asset` from a `SHA256SUMS` file (`<hex>  <name>`).
pub fn hash_from_sums(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let h = it.next()?;
        let n = it.next()?.trim_start_matches('*');
        (n == asset && h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}

pub use crate::tripwire::sha256_hex;

// ---------------------------------------------------------------- network

/// GET with a size cap. Redirects are followed by hand, at most a few, and
/// every hop must pass the same URL rule as the first request (https, or
/// http to a loopback address when the first request was one); with
/// `github_only` (the real GitHub API) every hop must also be a GitHub host.
/// Content is verified by hash afterwards, not by where it came from.
fn http_get(url: &str, max: u64, github_only: bool) -> Result<Vec<u8>, String> {
    let loopback_http = url.starts_with("http://");
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .redirects(0)
        .user_agent("ergon-updater")
        .build();
    let mut cur = url.to_string();
    for _hop in 0..=MAX_REDIRECTS {
        let allowed = if cur.starts_with("http://") { loopback_http && url_allowed(&cur) } else { url_allowed(&cur) };
        if !allowed || (github_only && !github_host(&cur)) {
            return Err(format!("refusing to fetch {}: only https from GitHub is allowed", short_url(&cur)));
        }
        let resp = match agent.get(&cur).set("Accept", "application/vnd.github+json, application/octet-stream").call() {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => r,
            Err(ureq::Error::Status(code, _)) => return Err(format!("{} answered HTTP {code}", short_url(&cur))),
            Err(other) => return Err(format!("could not reach {}: {other}", short_url(&cur))),
        };
        if (300..400).contains(&resp.status()) {
            let loc = resp.header("location").ok_or("a redirect had no location")?.to_string();
            cur = if loc.starts_with("https://") || loc.starts_with("http://") {
                loc
            } else if loc.starts_with('/') {
                let scheme_end = cur.find("://").map(|i| i + 3).unwrap_or(0);
                let origin_end = cur[scheme_end..].find('/').map(|i| i + scheme_end).unwrap_or(cur.len());
                format!("{}{loc}", &cur[..origin_end])
            } else {
                return Err("a redirect pointed somewhere this updater does not follow".to_string());
            };
            continue;
        }
        let mut out = Vec::new();
        resp.into_reader().take(max + 1).read_to_end(&mut out).map_err(|e| format!("download failed: {e}"))?;
        if out.len() as u64 > max {
            return Err(format!("download is larger than the {max} byte limit"));
        }
        return Ok(out);
    }
    Err("too many redirects".to_string())
}

/// A URL for an error message: scheme and host only, so a signed asset URL or
/// a path never ends up in what the page shows.
fn short_url(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let end = url[scheme_end..].find(['/', '?', '#']).map(|i| i + scheme_end).unwrap_or(url.len());
    url[..end].to_string()
}

// --------------------------------------------------------------- updater

fn load_persisted_mode(path: &Path) -> Option<Mode> {
    let raw = std::fs::read_to_string(path).ok()?;
    let v: Value = serde_json::from_str(&raw).ok()?;
    v.get("mode").and_then(Value::as_str).and_then(Mode::parse_strict)
}

impl Updater {
    /// Builds the updater from the environment. `prefix` is the app's name in
    /// capitals; `may_apply` is false when the process is shared (gated).
    pub fn from_env(prefix: &str, bin: &'static str, current: &'static str, default_repo: &str, may_apply: bool) -> Arc<Updater> {
        Self::from_env_in_dir(prefix, bin, current, default_repo, may_apply, None)
    }

    /// Builds the updater from the environment with optional persistence under `data_dir`.
    pub fn from_env_in_dir(
        prefix: &str,
        bin: &'static str,
        current: &'static str,
        default_repo: &str,
        may_apply: bool,
        data_dir: Option<&Path>,
    ) -> Arc<Updater> {
        let var = |k: &str| std::env::var(format!("{prefix}_UPDATE_{k}")).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let mode_path = data_dir.map(|d| d.join("update_config.json"));
        let persisted = mode_path.as_deref().and_then(load_persisted_mode);
        let mode = var("MODE")
            .map(|m| Mode::parse(&m))
            .or(persisted)
            .unwrap_or(Mode::Notify);
        let cfg = Config {
            bin,
            current,
            repo: var("REPO").unwrap_or_else(|| default_repo.to_string()),
            api: var("API").unwrap_or_else(|| "https://api.github.com".to_string()).trim_end_matches('/').to_string(),
            mode,
            exe: std::env::current_exe().unwrap_or_else(|_| PathBuf::from(bin)),
            allow_dev: var("DEV").as_deref() == Some("1"),
            may_apply,
            allow_unsigned: var("ALLOW_UNSIGNED").as_deref() == Some("1"),
        };
        let mut up = Updater::new(cfg);
        up.mode_path = mode_path;
        Arc::new(up)
    }

    pub fn new(cfg: Config) -> Updater {
        cleanup_leftovers(&cfg.exe);
        let initial_mode = cfg.mode;
        Updater {
            cfg,
            mode_path: None,
            home: Mutex::new(None),
            state: Mutex::new(State {
                mode: initial_mode,
                checked_at: None,
                latest: None,
                error: None,
                applied: None,
                ai_check: None,
                checking: None,
                held: None,
                tried: None,
                trial: None,
            }),
            apply_lock: Mutex::new(()),
        }
    }

    pub fn with_mode_path(mut self, path: PathBuf) -> Self {
        if let Some(m) = load_persisted_mode(&path) {
            self.state.lock().unwrap().mode = m;
        }
        self.mode_path = Some(path);
        self
    }

    /// Lets this updater try a new version on the company's own recent work before installing it.
    pub fn link_box(&self, data_dir: &Path, model: Arc<Mutex<crate::server::LiveModelConfig>>) {
        *self.home.lock().unwrap() = Some((data_dir.to_path_buf(), model));
        if let Some(held) = held_on_disk(data_dir) {
            self.state.lock().unwrap().held = Some(held);
        }
    }

    pub fn mode(&self) -> Mode {
        self.state.lock().unwrap().mode
    }

    /// Updates the live update policy (`off`, `notify`, `auto`) and persists it if configured.
    pub fn set_mode(&self, mode: Mode) -> Result<Value, String> {
        {
            let mut s = self.state.lock().unwrap();
            s.mode = mode;
        }
        if let Some(path) = &self.mode_path {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let payload = serde_json::to_vec_pretty(&json!({ "mode": mode.label() }))
                .map_err(|e| format!("failed to serialize update config: {e}"))?;
            crate::tools::atomic_write_bytes_with_mode(path, &payload, Some(0o600))
                .map_err(|e| format!("failed to save update config: {e}"))?;
        }
        Ok(self.snapshot())
    }

    /// Fetches the newest release and records whether it is newer.
    pub fn check_now(&self) -> Value {
        if self.mode() == Mode::Off {
            return self.snapshot();
        }
        let result = self.fetch_latest();
        let ai_check = self.fetch_ai_check();
        let mut s = self.state.lock().unwrap();
        s.checked_at = Some(now_secs());
        s.ai_check = ai_check.or(s.ai_check.take());
        match result {
            Ok(rel) => {
                s.error = None;
                if s.held.as_ref().is_some_and(|(v, _)| *v != rel.version) {
                    s.held = None;
                    self.forget_held();
                }
                s.latest = Some(rel);
            }
            Err(e) => s.error = Some(e),
        }
        drop(s);
        self.snapshot()
    }

    /// Best effort, from the same public API as the release: any trouble leaves what the box last knew.
    fn fetch_ai_check(&self) -> Option<(bool, String)> {
        let url = format!("{}/repos/{}/actions/workflows/real-model.yml/runs?branch=main&status=completed&per_page=10", self.cfg.api, self.cfg.repo);
        parse_ai_check(&serde_json::from_slice(&http_get(&url, MAX_JSON_BYTES, self.cfg.api == DEFAULT_API).ok()?).ok()?)
    }

    fn fetch_latest(&self) -> Result<Release, String> {
        if self.would_cross_edition() {
            return Err(CROSS_EDITION_MSG.to_string());
        }
        let url = format!("{}/repos/{}/releases/latest", self.cfg.api, self.cfg.repo);
        let body = http_get(&url, MAX_JSON_BYTES, self.cfg.api == DEFAULT_API)?;
        let v: Value = serde_json::from_slice(&body).map_err(|e| format!("release answer was not JSON: {e}"))?;
        parse_release(&v, self.cfg.bin)
    }

    /// What the page shows (default single-machine visibility).
    pub fn snapshot(&self) -> Value {
        let s = self.state.lock().unwrap();
        let available = s.latest.as_ref().map(|r| is_newer(&r.version, self.cfg.current)).unwrap_or(false);
        json!({
            "name": self.cfg.bin,
            "current": self.cfg.current,
            "mode": s.mode.label(),
            "repo": self.cfg.repo,
            "platform": target(),
            "checked_at": s.checked_at,
            "available": available,
            "latest": s.latest.as_ref().map(|r| r.version.clone()),
            "notes": s.latest.as_ref().filter(|_| available).map(|r| r.notes.clone()),
            "release_url": s.latest.as_ref().filter(|_| available).map(|r| r.url.clone()),
            "error": s.error,
            "staged": s.applied,
            "undone": read_record(&self.cfg.exe).undone,
            "on_trial": read_record(&self.cfg.exe).trial.is_some(),
            "checking": s.checking.map(|(done, of)| json!({"done": done, "of": of})),
            "held": self.held_line(&s),
            "tried": s.tried,
            "trial": s.trial,
            "can_apply": self.cfg.may_apply && s.mode != Mode::Off && available && s.applied.is_none() && !self.is_dev_build() && !self.would_cross_edition(),
            "dev_build": self.is_dev_build(),
            "ai_check": s.ai_check.as_ref().map(|(passed, at)| json!({"passed": passed, "at": at})),
        })
    }

    /// Caller-scoped snapshot including admin & gate metadata so authenticated admins
    /// behind a hosting gate can manage updates while non-admins see read-only status.
    pub fn snapshot_for_caller(&self, is_admin: bool, gated: bool) -> Value {
        let s = self.state.lock().unwrap();
        let available = s.latest.as_ref().map(|r| is_newer(&r.version, self.cfg.current)).unwrap_or(false);
        let dev_build = self.is_dev_build();
        json!({
            "name": self.cfg.bin,
            "current": self.cfg.current,
            "mode": s.mode.label(),
            "repo": self.cfg.repo,
            "platform": target(),
            "checked_at": s.checked_at,
            "available": available,
            "latest": s.latest.as_ref().map(|r| r.version.clone()),
            "notes": s.latest.as_ref().filter(|_| available).map(|r| r.notes.clone()),
            "release_url": s.latest.as_ref().filter(|_| available).map(|r| r.url.clone()),
            "error": s.error,
            "staged": s.applied,
            "undone": read_record(&self.cfg.exe).undone,
            "on_trial": read_record(&self.cfg.exe).trial.is_some(),
            "is_admin": is_admin,
            "can_manage": is_admin,
            "gated": gated,
            "checking": s.checking.map(|(done, of)| json!({"done": done, "of": of})),
            "held": self.held_line(&s),
            "tried": s.tried,
            "trial": s.trial,
            "can_apply": is_admin && s.mode != Mode::Off && available && s.applied.is_none() && !dev_build,
            "ai_check": s.ai_check.as_ref().map(|(passed, at)| json!({"passed": passed, "at": at})),
            "dev_build": dev_build,
        })
    }

    /// The held version and its line, while that version is still the newest one out.
    fn held_line(&self, s: &State) -> Value {
        match (&s.held, &s.latest) {
            (Some((v, line)), Some(r)) if *v == r.version => json!({"version": v, "line": line}),
            _ => Value::Null,
        }
    }

    fn forget_held(&self) {
        if let Some((dir, _)) = &*self.home.lock().unwrap() {
            let _ = std::fs::remove_file(dir.join(HELD_FILE));
        }
    }

    fn is_dev_build(&self) -> bool {
        !self.cfg.allow_dev && self.cfg.exe.components().any(|c| c.as_os_str() == "target")
    }

    /// Downloads, verifies and installs the newest release. Returns the new
    /// version; the running process keeps running the old build until restart.
    pub fn apply(&self) -> Result<String, String> {
        self.apply_inner(self.cfg.may_apply, false)
    }

    /// Downloads, verifies and installs the newest release on behalf of an
    /// already-authenticated administrator (including behind a hosting gate).
    /// It is first tried on the company's recent work; a version that makes any of it worse is held back.
    pub fn apply_authorized(&self) -> Result<String, String> {
        self.apply_inner(true, false)
    }

    /// The same, without the trial: an administrator's call to install a held version anyway.
    pub fn apply_authorized_anyway(&self) -> Result<String, String> {
        self.apply_inner(true, true)
    }

    fn apply_inner(&self, authorized_admin: bool, anyway: bool) -> Result<String, String> {
        if !authorized_admin {
            return Err("this installation is shared, so only its operator can update it".to_string());
        }
        if self.mode() == Mode::Off {
            return Err("updates are turned off".to_string());
        }
        let _one_at_a_time = self.apply_lock.lock().unwrap_or_else(|e| e.into_inner());
        if self.would_cross_edition() {
            return Err(CROSS_EDITION_MSG.to_string());
        }
        if self.is_dev_build() {
            return Err("this is a cargo-built binary; update it with git pull and cargo build".to_string());
        }
        if self.state.lock().unwrap().latest.is_none() {
            self.check_now();
        }
        let rel = {
            let s = self.state.lock().unwrap();
            match &s.latest {
                Some(r) if is_newer(&r.version, self.cfg.current) => r.clone(),
                Some(_) => return Err("already on the newest version".to_string()),
                None => return Err(s.error.clone().unwrap_or_else(|| "could not look up the newest version".to_string())),
            }
        };
        if self.state.lock().unwrap().applied.as_deref() == Some(rel.version.as_str()) {
            return Ok(rel.version);
        }
        install(&self.cfg, &rel, &|staged| if anyway { Ok(()) } else { self.try_on_recent_work(staged, &rel) })?;
        {
            let mut s = self.state.lock().unwrap();
            s.applied = Some(rel.version.clone());
            s.held = None;
        }
        self.forget_held();
        Ok(rel.version)
    }

    /// Tries the staged build on the company's recent finished tasks (see `update_replay`). `Err` is the one plain
    /// line an administrator reads, and the version is then held back.
    fn try_on_recent_work(&self, staged: &Path, rel: &Release) -> Result<(), String> {
        let Some((data_dir, model)) = self.home.lock().unwrap().clone() else { return Ok(()) };
        let model = model.lock().unwrap().clone();
        if !crate::model_configured_for(&model.model_base_url, model.api_key.is_some()) {
            return Ok(());
        }
        let outcome = crate::update_replay::check(&self.cfg.exe, staged, &data_dir, &model, &|done, of| self.state.lock().unwrap().checking = Some((done, of)));
        self.state.lock().unwrap().checking = None;
        let version = &rel.version;
        let (line, report) = match outcome {
            Outcome::Skipped => return Ok(()),
            Outcome::Done(r) => {
                let mut s = self.state.lock().unwrap();
                let cost = r.cost.as_ref().map(|c| json!({"pairs": c.pairs, "steps": c.steps, "tokens": c.tokens, "time": c.time}));
                s.trial = Some(json!({"tried": r.tried, "worse": r.worse.len(), "same": r.same, "secs": r.secs, "calls": r.calls, "tokens": r.tokens, "cost": cost}));
                if r.worse.is_empty() && r.costlier().is_none() {
                    s.tried = Some(r.line());
                    return Ok(());
                }
                drop(s);
                (format!("{} Version {version} was not installed.", r.line()), Some(r))
            }
            Outcome::Failed(why) => (format!("Version {version} was not installed: it could not be tried on your recent work ({why})."), None),
        };
        self.state.lock().unwrap().held = Some((version.clone(), line.clone()));
        let _ = crate::tools::atomic_write_bytes(&data_dir.join(HELD_FILE), json!({"version": version, "line": line}).to_string().as_bytes());
        if let Some(r) = report {
            crate::update_replay::report_held(&data_dir, version, &r);
        }
        Err(line)
    }

    /// What `auto` mode does with a newer release: install it, unless it is one that was swapped back here or
    /// held back after a trial; a person can still choose those. With work to try it on, it waits for a quiet
    /// hour. `Ok(false)` means it is still waiting.
    fn apply_unattended(&self, quiet: bool) -> Result<bool, String> {
        let latest = self.state.lock().unwrap().latest.as_ref().map(|r| r.version.clone());
        let held = self.state.lock().unwrap().held.as_ref().map(|(v, _)| v.clone());
        if latest.is_some() && (latest == read_record(&self.cfg.exe).undone || latest == held) {
            return Ok(true);
        }
        let has_history = self.home.lock().unwrap().as_ref().is_some_and(|(dir, _)| crate::update_replay::has_history(dir));
        if has_history && !quiet {
            return Ok(false);
        }
        match self.apply() {
            // A held version is already on the page; it is not a failure of the updater.
            Err(_) if self.state.lock().unwrap().held.as_ref().map(|(v, _)| v) == latest.as_ref() => Ok(true),
            r => r.map(|_| true),
        }
    }

    /// Starts the new build in place of this process. Does not return on success.
    pub fn restart(&self) -> Result<(), String> {
        self.restart_inner(self.cfg.may_apply)
    }

    /// Starts the new build in place of this process on behalf of an authenticated admin.
    pub fn restart_authorized(&self) -> Result<(), String> {
        self.restart_inner(true)
    }

    fn restart_inner(&self, authorized_admin: bool) -> Result<(), String> {
        if !authorized_admin {
            return Err("this installation is shared, so only its operator can restart it".to_string());
        }
        if self.state.lock().unwrap().applied.is_none() {
            return Err("no update is waiting for a restart".to_string());
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        relaunch(&self.cfg.exe, &args)
    }

    /// Checks soon after start and then every few hours. In `auto` mode a
    /// newer release is also installed (a restart is still the user's call).
    pub fn start_background(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_CHECK_AFTER);
            loop {
                let mode = me.mode();
                let mut wait = CHECK_EVERY;
                if mode != Mode::Off {
                    let snap = me.check_now();
                    if mode == Mode::Auto && snap["available"] == json!(true) {
                        match me.apply_unattended(quiet_now()) {
                            Ok(true) => {}
                            Ok(false) => wait = WAIT_FOR_QUIET,
                            Err(e) => me.state.lock().unwrap().error = Some(e),
                        }
                    }
                }
                std::thread::sleep(wait);
            }
        });
    }
}

/// Nobody is mid-task and it is the small hours (midnight to 5) of the box's own day.
fn quiet_now() -> bool {
    let now = crate::records::now_millis();
    crate::RUNS_IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst) == 0 && small_hours(now, crate::records::local_offset_minutes(now))
}

fn small_hours(now_ms: u64, offset_minutes: i64) -> bool {
    (now_ms as i64 / 60_000 + offset_minutes).rem_euclid(1440) < 5 * 60
}

/// Download, verify, prove, let `gate` try the new build, and swap. Any failure leaves the installed file alone.
fn install(cfg: &Config, rel: &Release, gate: &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> {
    let github_only = cfg.api == DEFAULT_API;
    if let Some(n) = rel.asset_size {
        if n > MAX_ASSET_BYTES {
            return Err(format!("the release file is {n} bytes, over the {MAX_ASSET_BYTES} byte limit"));
        }
    }
    let u = rel.sums_url.as_ref().ok_or("the release has no checksum, so it will not be installed")?;
    let bundle_url = match (&rel.sums_bundle_url, cfg.allow_unsigned && !github_only) {
        (_, true) => None,
        (Some(b), false) => Some(b),
        (None, false) => return Err("the release is not signed (no SHA256SUMS.sigstore.json), so it will not be installed".to_string()),
    };
    let sums = http_get(u, MAX_JSON_BYTES, github_only)?;
    if let Some(b) = bundle_url {
        let bundle = String::from_utf8_lossy(&http_get(b, MAX_JSON_BYTES, github_only)?).to_string();
        let identity = format!("https://github.com/{}/.github/workflows/release.yml@refs/", cfg.repo);
        crate::sigstore::verify_blob(&sums, &bundle, &identity, RELEASE_ISSUER)
            .map_err(|e| format!("the release's signature does not check out ({e}), so it will not be installed"))?;
    }
    let sums = String::from_utf8_lossy(&sums);
    let expected = hash_from_sums(&sums, &rel.asset_name).ok_or_else(|| format!("SHA256SUMS has no entry for {}", rel.asset_name))?;
    if rel.digest.as_ref().is_some_and(|d| *d != expected) {
        return Err("the release's two checksums disagree".to_string());
    }
    let bytes = http_get(&rel.asset_url, MAX_ASSET_BYTES, github_only)?;
    if let Some(n) = rel.asset_size {
        if bytes.len() as u64 != n {
            return Err(format!("downloaded {} bytes, the release says {n}", bytes.len()));
        }
    }
    let got = sha256_hex(&bytes);
    if got != expected {
        return Err("the download does not match its checksum, so it was discarded".to_string());
    }
    let dir = cfg.exe.parent().ok_or("cannot find the install folder")?;
    let staged = dir.join(format!("{}.new", file_name(&cfg.exe)));
    std::fs::write(&staged, &bytes).map_err(|e| format!("cannot write {}: {e}", file_name(&staged)))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&cfg.exe).map(|m| m.permissions().mode()).unwrap_or(0o755) | 0o755;
        let _ = std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(mode & 0o7777));
    }
    if let Err(e) = prove_version(&staged, &rel.version).and_then(|_| gate(&staged)) {
        let _ = std::fs::remove_file(&staged);
        return Err(e);
    }
    let before = match keep_previous(&cfg.exe, cfg.current, &rel.version) {
        Ok(before) => before,
        Err(e) => {
            let _ = std::fs::remove_file(&staged);
            return Err(e);
        }
    };
    if let Err(e) = swap(&cfg.exe, &staged) {
        let _ = std::fs::remove_file(&staged);
        let _ = write_record(&cfg.exe, &before);
        return Err(e);
    }
    Ok(())
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "app".to_string())
}

/// Starts the command, retrying the one transient failure "Text file busy": a fork elsewhere
/// in this process can still hold a freshly written file open for a moment. Any other error
/// is returned at once.
pub(crate) fn spawn_retrying_busy(cmd: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match cmd.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < 20 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(25));
            }
            r => return r,
        }
    }
}

/// Runs the downloaded file with `--version` and requires the expected version
/// in its output, so a wrong or damaged build is never swapped in.
fn prove_version(staged: &Path, version: &str) -> Result<(), String> {
    let mut cmd = std::process::Command::new(staged);
    cmd.arg("--version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null());
    let mut child = spawn_retrying_busy(&mut cmd).map_err(|e| format!("the downloaded file does not run on this machine: {e}"))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > Duration::from_secs(10) => {
                let _ = child.kill();
                return Err("the downloaded file did not answer --version".to_string());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("could not check the downloaded file: {e}")),
        }
    }
    let mut out = String::new();
    if let Some(so) = child.stdout.take() {
        let _ = so.take(4096).read_to_string(&mut out);
    }
    if out.split_whitespace().any(|w| w.trim_start_matches('v') == version) {
        Ok(())
    } else {
        Err(format!("the downloaded file reports '{}' instead of version {version}", out.trim().chars().take(60).collect::<String>()))
    }
}

#[cfg(unix)]
fn swap(exe: &Path, staged: &Path) -> Result<(), String> {
    std::fs::rename(staged, exe).map_err(|e| format!("cannot replace {}: {e}", file_name(exe)))
}

#[cfg(windows)]
fn swap(exe: &Path, staged: &Path) -> Result<(), String> {
    let primary = exe.with_extension("old");
    let _ = std::fs::remove_file(&primary);
    let aside = if !primary.exists() {
        primary
    } else {
        // Another process (such as the node agent) may still map the prior .old file until it restarts.
        exe.with_extension(format!("old.{}.{}", std::process::id(), crate::records::now_millis()))
    };
    std::fs::rename(exe, &aside).map_err(|e| format!("cannot move {} aside: {e}", file_name(exe)))?;
    if let Err(e) = std::fs::rename(staged, exe) {
        let _ = std::fs::rename(&aside, exe);
        return Err(format!("cannot put the new build in place: {e}"));
    }
    Ok(())
}

/// A throwaway copy run only to try a version (`update_replay`). The running build is started on one from its own file,
/// so it must not tidy, guard or swap anything beside that file: the staged version is waiting there.
fn is_replay_copy() -> bool {
    std::env::var("ERGON_REPLAY_COPY").as_deref() == Ok("1")
}

/// Removes files a previous update left next to the executable.
fn cleanup_leftovers(exe: &Path) {
    if is_replay_copy() {
        return;
    }
    let _ = std::fs::remove_file(exe.with_extension("old"));
    if let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem().and_then(|s| s.to_str())) {
        let prefix = format!("{stem}.old.");
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().starts_with(&prefix) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
    let _ = std::fs::remove_file(beside(exe, "new"));
    let _ = std::fs::remove_file(beside(exe, "prev.new"));
}

/// The node agent starts over so that it runs the build now on disk: in place on Unix. On Windows it ends with
/// a failure, which the scheduled task that runs it answers by starting it again within a minute.
pub fn restart_node_agent(exe: &Path, args: &[String]) -> i32 {
    #[cfg(unix)]
    let _ = relaunch(exe, args);
    #[cfg(not(unix))]
    let _ = (exe, args);
    1
}

#[cfg(unix)]
fn relaunch(exe: &Path, args: &[String]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let err = std::process::Command::new(exe).args(args).exec();
    Err(format!("could not start the new build: {err}"))
}

#[cfg(windows)]
fn relaunch(exe: &Path, args: &[String]) -> Result<(), String> {
    // As the service, fail on purpose: its recovery action starts the program now in place, still as the
    // service. A copy started here would run outside it, leaving the service stopped.
    if crate::service::running_as_service() {
        std::process::exit(1);
    }
    std::process::Command::new(exe).args(args).spawn().map_err(|e| format!("could not start the new build: {e}"))?;
    std::process::exit(0);
}

// ------------------------------------------------- keeping the previous program
//
// An update copies the program it is about to replace to `<name>.prev` and notes
// the new version "on trial" in `<name>.update.json`, both beside the executable.
// The next start of the new version holds `<name>.update.lock` and confirms
// itself once its server answers. If an earlier start never got that far, or the
// server stays silent, the previous program is put back and started instead.
//
// shortcut: this restores the program, not the data folder. Before the first
// release that rewrites stored data so that the old program cannot read it, that
// release must not be swapped back by itself.

/// How long a new version runs before it is first asked whether it is answering.
const ANSWER_AFTER: Duration = Duration::from_secs(15);
const ASK_EVERY: Duration = Duration::from_secs(2);
/// How long a new version may stay silent before the previous one returns.
const TRIAL_DEADLINE: Duration = Duration::from_secs(180);

#[derive(Clone, Default, Debug, PartialEq)]
struct Record {
    /// The installed version, until it has answered once.
    trial: Option<Trial>,
    /// The last version that was swapped back; `auto` mode leaves it alone.
    undone: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Trial {
    version: String,
    /// The version kept as `<name>.prev`.
    from: String,
    /// Starts that have neither answered nor been stopped on purpose.
    starts: u64,
}

fn beside(exe: &Path, suffix: &str) -> PathBuf {
    exe.with_file_name(format!("{}.{suffix}", file_name(exe)))
}

fn read_record(exe: &Path) -> Record {
    let v: Value = std::fs::read(beside(exe, "update.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
    let t = &v["trial"];
    Record {
        trial: t["version"].as_str().map(|version| Trial {
            version: version.to_string(),
            from: t["from"].as_str().unwrap_or("").to_string(),
            starts: t["starts"].as_u64().unwrap_or(0),
        }),
        undone: v["undone"].as_str().map(str::to_string),
    }
}

fn write_record(exe: &Path, r: &Record) -> Result<(), String> {
    let trial = r.trial.as_ref().map(|t| json!({"version": t.version, "from": t.from, "starts": t.starts}));
    let path = beside(exe, "update.json");
    let body = json!({"trial": trial, "undone": r.undone}).to_string();
    crate::tools::atomic_write_bytes_with_mode(&path, body.as_bytes(), Some(0o644)).map_err(|e| format!("cannot write {}: {}", file_name(&path), e.kind()))
}

/// Run before the swap. Returns the record as it was, to restore if the swap fails.
fn keep_previous(exe: &Path, current: &str, new: &str) -> Result<Record, String> {
    let before = read_record(exe);
    let prev = beside(exe, "prev");
    let from = match &before.trial {
        // The installed program has never answered, so the one kept before it is
        // still the last that worked.
        Some(t) if prev.is_file() => t.from.clone(),
        _ => {
            let part = beside(exe, "prev.new");
            let copied = std::fs::copy(exe, &part).and_then(|_| {
                // Best effort: an install without write permission cannot be synced.
                if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&part) {
                    let _ = f.sync_all();
                }
                std::fs::rename(&part, &prev)
            });
            if let Err(e) = copied {
                let _ = std::fs::remove_file(&part);
                return Err(format!("cannot keep a copy of {}, so it was not replaced: {}", file_name(exe), e.kind()));
            }
            current.to_string()
        }
    };
    let mut record = before.clone();
    record.trial = Some(Trial { version: new.to_string(), from, starts: 0 });
    if record.undone.as_deref() == Some(new) {
        record.undone = None;
    }
    write_record(exe, &record)?;
    Ok(before)
}

/// Puts the kept program back over a version that did not work. Returns the
/// version it restored.
fn go_back(exe: &Path) -> Result<String, String> {
    let mut record = read_record(exe);
    let Some(trial) = record.trial.take() else { return Err("no new version is on trial".to_string()) };
    let prev = beside(exe, "prev");
    if !prev.is_file() {
        let _ = write_record(exe, &record);
        return Err(format!("{} is missing", file_name(&prev)));
    }
    // Noted before the swap, so that `auto` mode cannot reinstall it even if
    // this process is cut short here.
    record.undone = Some(trial.version.clone());
    write_record(exe, &Record { trial: Some(trial.clone()), undone: record.undone.clone() })?;
    swap(exe, &prev)?;
    let _ = write_record(exe, &record);
    Ok(trial.from)
}

/// A start of a new version that has not answered yet. The lock is held for the
/// life of the process, so a second launch leaves the trial alone.
pub struct TrialRun {
    exe: PathBuf,
    version: String,
    _lock: std::fs::File,
}

impl TrialRun {
    fn pending(&self) -> bool {
        read_record(&self.exe).trial.is_some_and(|t| t.version == self.version)
    }

    fn change(&self, f: impl FnOnce(&mut Record)) {
        if self.pending() {
            let mut record = read_record(&self.exe);
            f(&mut record);
            if let Err(e) = write_record(&self.exe, &record) {
                crate::logging::warn("ergon::update", &e);
            }
        }
    }

    /// It answered: it stays.
    fn confirm(&self) {
        self.change(|r| r.trial = None);
    }

    /// Stopped for a reason that says nothing about this version.
    fn stopped_on_purpose(&self) {
        self.change(|r| {
            if let Some(t) = &mut r.trial {
                t.starts = 0;
            }
        });
    }
}

pub enum Boot {
    Normal,
    OnTrial(TrialRun),
    /// The previous program (this version of it) was put back; start it instead.
    WentBack(String),
}

/// Looks at the record before serving. `running` is this build's version.
pub fn boot_guard(exe: &Path, running: &str) -> Boot {
    if read_record(exe).trial.is_none() {
        return Boot::Normal;
    }
    let Ok(lock) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(beside(exe, "update.lock")) else {
        return Boot::Normal;
    };
    if lock.try_lock().is_err() {
        // Another process is the trial run: opening Ergon again is not a failure.
        return Boot::Normal;
    }
    let mut record = read_record(exe);
    let Some(trial) = record.trial.as_mut() else { return Boot::Normal };
    if trial.version != running {
        // Reinstalled some other way: nothing here is on trial any more.
        record.trial = None;
        let _ = write_record(exe, &record);
        return Boot::Normal;
    }
    if trial.starts > 0 {
        return match go_back(exe) {
            Ok(from) => Boot::WentBack(from),
            Err(e) => {
                crate::logging::error("ergon::update", &format!("version {running} did not start properly and the previous one could not be put back: {e}"));
                Boot::Normal
            }
        };
    }
    trial.starts = 1;
    if let Err(e) = write_record(exe, &record) {
        crate::logging::warn("ergon::update", &e);
        return Boot::Normal;
    }
    Boot::OnTrial(TrialRun { exe: exe.to_path_buf(), version: running.to_string(), _lock: lock })
}

static TRIAL: std::sync::OnceLock<TrialRun> = std::sync::OnceLock::new();

/// Called when the program is about to serve. Starts the previous program in
/// place of this one if the new version has already failed once, and watches a
/// version that is on trial.
pub fn guard_start(exe: &Path, running: &str, args: &[String]) {
    if is_replay_copy() {
        return;
    }
    match boot_guard(exe, running) {
        Boot::Normal => {}
        Boot::WentBack(from) => {
            crate::logging::error("ergon::update", &format!("version {running} did not start properly; going back to {from}"));
            if let Err(e) = relaunch(exe, args) {
                crate::logging::error("ergon::update", &e);
            }
        }
        Boot::OnTrial(trial) => {
            // From here on a stop request is recorded instead of killing the
            // process outright, so it is not mistaken for a failed start.
            crate::server::install_shutdown_handlers();
            if TRIAL.set(trial).is_err() {
                return;
            }
            let args = args.to_vec();
            std::thread::spawn(move || {
                let Some(trial) = TRIAL.get() else { return };
                if swap_back_if_silent(trial, TRIAL_DEADLINE, crate::server::shutdown_requested) {
                    crate::logging::error("ergon::update", &format!("version {} never answered; the previous version is back", trial.version));
                    if let Err(e) = relaunch(&trial.exe, &args) {
                        crate::logging::error("ergon::update", &e);
                    }
                }
            });
        }
    }
}

/// Waits for a trial to be confirmed. True if the deadline passed first and the
/// previous program was put back.
fn swap_back_if_silent(trial: &TrialRun, deadline: Duration, stopping: impl Fn() -> bool) -> bool {
    let started = std::time::Instant::now();
    while trial.pending() && !stopping() {
        let left = deadline.saturating_sub(started.elapsed());
        if left.is_zero() {
            return match go_back(&trial.exe) {
                Ok(_) => true,
                Err(e) => {
                    crate::logging::error("ergon::update", &format!("the previous version could not be put back: {e}"));
                    false
                }
            };
        }
        std::thread::sleep(left.min(Duration::from_millis(200)));
    }
    false
}

/// For the server, once it accepts connections: if this start is a trial, ask it
/// whether it answers and keep the new version when it does. `cert_sha256` is set
/// when it serves HTTPS, `gate` when it expects the hosting gate header.
pub fn confirm_when_answering(addr: SocketAddr, cert_sha256: Option<String>, gate: Option<String>) {
    let Some(trial) = TRIAL.get() else { return };
    std::thread::spawn(move || {
        std::thread::sleep(ANSWER_AFTER);
        while trial.pending() {
            if answers_health(addr, cert_sha256.as_deref(), gate.as_deref()) {
                trial.confirm();
                crate::logging::info("ergon::update", &format!("version {} is answering; the update is kept", trial.version));
                return;
            }
            std::thread::sleep(ASK_EVERY);
        }
    });
}

/// A stop that was asked for, or an address that cannot be opened, is not the
/// new version's failure.
pub fn trial_stopped_on_purpose() {
    if let Some(trial) = TRIAL.get() {
        trial.stopped_on_purpose();
    }
}

/// Whether this server answers its own health check. Any answer short of a 5xx
/// counts: a refusal still shows the program is serving, and no setting of a hub
/// may undo a good update.
fn answers_health(mut addr: SocketAddr, cert_sha256: Option<&str>, gate: Option<&str>) -> bool {
    if addr.ip().is_unspecified() {
        let loopback: IpAddr = if addr.is_ipv4() { Ipv4Addr::LOCALHOST.into() } else { Ipv6Addr::LOCALHOST.into() };
        addr.set_ip(loopback);
    }
    let wait = Duration::from_secs(5);
    let Ok(mut socket) = TcpStream::connect_timeout(&addr, wait) else { return false };
    let _ = socket.set_read_timeout(Some(wait));
    let _ = socket.set_write_timeout(Some(wait));
    let gate = gate.filter(|g| !g.contains(['\r', '\n'])).map(|g| format!("X-Ergon-Gate: {g}\r\n")).unwrap_or_default();
    // The loopback name passes the server's Host check on every setup.
    let request = format!("GET /api/health HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{gate}Connection: close\r\n\r\n", addr.port());
    let Some(pin) = cert_sha256 else { return answered(&mut socket, &request) };
    let Ok(mut tls) = pinned_client(pin, addr.ip()) else { return false };
    answered(&mut rustls::Stream::new(&mut tls, &mut socket), &request)
}

fn answered(stream: &mut (impl Read + Write), request: &str) -> bool {
    if stream.write_all(request.as_bytes()).and_then(|()| stream.flush()).is_err() {
        return false;
    }
    // "HTTP/1.1 200" is 12 bytes.
    let mut head = [0u8; 12];
    stream.read_exact(&mut head).is_ok() && head.starts_with(b"HTTP/1.") && (b'1'..=b'4').contains(&head[9])
}

/// A TLS client that talks only to the certificate this server loaded. It is
/// often self-signed, so there is no chain to check.
fn pinned_client(cert_sha256: &str, ip: IpAddr) -> Result<rustls::ClientConnection, rustls::Error> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(OnlyThisCert { sha256: cert_sha256.to_string(), provider: provider.clone() });
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    rustls::ClientConnection::new(Arc::new(config), ServerName::IpAddress(ip.into()))
}

#[derive(Debug)]
struct OnlyThisCert {
    sha256: String,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for OnlyThisCert {
    fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        if crate::tripwire::sha256_hex(end_entity.as_ref()) == self.sha256 {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("not this server's certificate".to_string()))
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

// ----------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn versions_compare_and_odd_tags_are_ignored() {
        assert!(is_newer("v0.2.1", "0.2.0"));
        assert!(is_newer("1.0.0", "0.9.9"));
        assert!(!is_newer("0.2.0", "0.2.0"));
        assert!(!is_newer("0.1.9", "0.2.0"));
        assert!(!is_newer("0.3.0-rc1", "0.2.0"));
        assert!(!is_newer("nightly", "0.2.0"));
        assert!(parse_version("1.2").is_none() && parse_version("1.2.3.4").is_none());
    }

    #[test]
    fn urls_must_be_https_or_loopback_http() {
        assert!(url_allowed("https://api.github.com/x"));
        assert!(url_allowed("http://127.0.0.1:9000/x"));
        assert!(url_allowed("http://localhost/x"));
        assert!(!url_allowed("http://example.com/x"));
        assert!(!url_allowed("ftp://x"));
        assert!(!url_allowed("file:///etc/passwd"));
        assert!(!url_allowed("https://"));
    }

    #[test]
    fn sums_parse_and_hashes_are_sha256() {
        let sums = format!("{}  other\n{}  *ergon-x\n", "a".repeat(64), "B".repeat(64));
        assert_eq!(hash_from_sums(&sums, "ergon-x").unwrap(), "b".repeat(64));
        assert!(hash_from_sums(&sums, "missing").is_none());
        assert!(hash_from_sums("short  ergon-x", "ergon-x").is_none());
        assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }

    #[test]
    fn release_json_needs_a_platform_asset_and_ignores_prereleases() {
        let name = asset_name("ergon");
        let ok = json!({"tag_name": "v0.3.0", "body": "notes", "html_url": "u", "assets": [
            {"name": name, "browser_download_url": "https://x/a", "size": 3, "digest": "sha256:ABCDEF"},
            {"name": "SHA256SUMS", "browser_download_url": "https://x/s"},
            {"name": "SHA256SUMS.sigstore.json", "browser_download_url": "https://x/b"}]});
        let r = parse_release(&ok, "ergon").unwrap();
        assert_eq!((r.version.as_str(), r.asset_size, r.digest.as_deref()), ("0.3.0", Some(3), Some("abcdef")));
        assert_eq!(r.sums_bundle_url.as_deref(), Some("https://x/b"));
        assert!(r.sums_url.is_some());
        assert!(parse_release(&json!({"tag_name": "v0.3.0", "prerelease": true, "assets": []}), "ergon").is_err());
        assert!(parse_release(&json!({"tag_name": "v0.3.0", "assets": [{"name": "other"}]}), "ergon").unwrap_err().contains("no build for this platform"));
        assert!(parse_release(&json!({"tag_name": "weekly", "assets": []}), "ergon").is_err());
    }

    #[test]
    fn the_release_page_link_is_only_ever_an_http_or_https_url() {
        let name = asset_name("ergon");
        let with = |u: Value| {
            let v = json!({"tag_name": "v0.3.0", "html_url": u, "assets": [{"name": name, "browser_download_url": "https://x/a"}]});
            parse_release(&v, "ergon").unwrap().url
        };
        assert_eq!(with(json!("https://github.com/o/r/releases/tag/v0.3.0")), "https://github.com/o/r/releases/tag/v0.3.0");
        for bad in ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "data:text/html,<b>x</b>", "file:///etc/passwd", "//evil.example/x", " https://x", "u"] {
            assert_eq!(with(json!(bad)), "", "{bad} must not reach the page as a link");
        }
        assert_eq!(with(json!(7)), "");
    }

    // ---- a mock GitHub: releases/latest, SHA256SUMS and the binary asset

    struct Mock {
        port: u16,
    }

    fn mock(version: &str, asset: Vec<u8>, sums_hash: Option<String>, declared_size: Option<usize>) -> Mock {
        mock_signed(version, asset, sums_hash, declared_size, None)
    }

    fn mock_signed(version: &str, asset: Vec<u8>, sums_hash: Option<String>, declared_size: Option<usize>, bundle: Option<String>) -> Mock {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let name = asset_name("ergon");
        let sums = sums_hash.map(|h| format!("{h}  {name}\n"));
        let version = version.to_string();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                if let Some(loc) = redirect_target(&path) {
                    let _ = s.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
                    continue;
                }
                let (ctype, body): (&str, Vec<u8>) = if path.ends_with("/releases/latest") {
                    let mut assets = vec![json!({"name": name, "browser_download_url": format!("http://127.0.0.1:{port}/dl/asset"), "size": declared_size.unwrap_or(asset.len())})];
                    if sums.is_some() {
                        assets.push(json!({"name": "SHA256SUMS", "browser_download_url": format!("http://127.0.0.1:{port}/dl/sums")}));
                    }
                    if bundle.is_some() {
                        assets.push(json!({"name": "SHA256SUMS.sigstore.json", "browser_download_url": format!("http://127.0.0.1:{port}/dl/bundle")}));
                    }
                    ("application/json", json!({"tag_name": format!("v{version}"), "body": "What is new", "html_url": "http://x/r", "assets": assets}).to_string().into_bytes())
                } else if path.contains("/actions/workflows/real-model.yml/runs") {
                    // Newest first: a run that skipped itself in seconds, then one that really ran and failed.
                    let run = |c: &str, from: &str, to: &str| json!({"conclusion": c, "run_started_at": from, "updated_at": to});
                    ("application/json", json!({"workflow_runs": [run("success", "2026-12-08T09:00:00Z", "2026-12-08T09:00:12Z"), run("failure", "2026-12-08T06:23:00Z", "2026-12-08T06:28:30Z")]}).to_string().into_bytes())
                } else if path == "/dl/asset" {
                    ("application/octet-stream", asset.clone())
                } else if path == "/dl/sums" {
                    ("text/plain", sums.clone().unwrap_or_default().into_bytes())
                } else if path == "/dl/bundle" {
                    ("application/json", bundle.clone().unwrap_or_default().into_bytes())
                } else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    continue;
                };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(&body);
            }
        });
        Mock { port }
    }

    fn redirect_target(path: &str) -> Option<&'static str> {
        match path {
            "/dl/r-file" => Some("file:///etc/passwd"),
            "/dl/r-http" => Some("http://127.0.0.2:1/x"),
            "/dl/r-loop" => Some("/dl/r-loop"),
            "/dl/r-rel" => Some("/dl/asset"),
            _ => None,
        }
    }

    fn fake_exe(dir: &Path, version: &str) -> PathBuf {
        let p = dir.join("ergon");
        std::fs::write(&p, format!("#!/bin/sh\necho 'ergon {version}'\n")).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        p
    }

    fn updater(m: &Mock, exe: &Path, mode: Mode, may_apply: bool) -> Updater {
        Updater::new(Config {
            bin: "ergon",
            current: "0.2.0",
            repo: "o/r".to_string(),
            api: format!("http://127.0.0.1:{}", m.port),
            mode,
            exe: exe.to_path_buf(),
            allow_dev: false,
            may_apply,
            allow_unsigned: true,
        })
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ergon-upd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[cfg(unix)]
    #[test]
    fn a_file_that_is_briefly_still_open_for_writing_is_retried_not_refused() {
        // exec of a file somebody still holds open for writing fails with "Text file busy";
        // a fork elsewhere in the process can cause that for a moment after the download is written
        let dir = tmp("busy");
        let p = fake_exe(&dir, "0.3.0");
        let writer = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            drop(writer);
        });
        prove_version(&p, "0.3.0").expect("a busy file is retried, not refused");
    }

    #[test]
    fn the_ai_check_is_the_newest_run_that_really_ran() {
        let run = |c: &str, from: &str, to: &str| json!({"conclusion": c, "run_started_at": from, "updated_at": to});
        let (skipped, passed, red) = (run("success", "2026-12-08T09:00:00Z", "2026-12-08T09:00:12Z"), run("success", "2026-12-08T06:23:00Z", "2026-12-08T06:27:30Z"), run("timed_out", "2026-12-07T06:23:00Z", "2026-12-07T06:53:00Z"));
        let cancelled = run("cancelled", "2026-12-08T10:00:00Z", "2026-12-08T10:00:05Z");
        let got = |runs: Vec<&Value>| parse_ai_check(&json!({"workflow_runs": runs}));
        assert_eq!(got(vec![&skipped, &passed, &red]), Some((true, "2026-12-08T06:27:30Z".to_string())), "a run that skipped itself says nothing");
        assert_eq!(got(vec![&cancelled, &skipped, &red, &passed]), Some((false, "2026-12-07T06:53:00Z".to_string())), "a timeout is red; cancelled runs say nothing");
        assert_eq!(got(vec![&skipped]), None);
        assert_eq!(parse_ai_check(&json!({"message": "Not Found"})), None, "a repository without the check");
    }

    #[test]
    fn a_red_ai_check_shows_in_the_update_page_and_a_repository_without_one_shows_nothing() {
        let dir = tmp("aicheck");
        let m = mock("0.2.0", b"x".to_vec(), None, None);
        let u = updater(&m, &fake_exe(&dir, "0.2.0"), Mode::Notify, false);
        assert_eq!(u.snapshot()["ai_check"], Value::Null, "not looked up yet");
        assert_eq!(u.check_now()["ai_check"], json!({"passed": false, "at": "2026-12-08T06:28:30Z"}));
        let off = updater(&m, &fake_exe(&dir, "0.2.0"), Mode::Off, false);
        assert_eq!(off.check_now()["ai_check"], Value::Null, "an update mode of off looks nothing up");
    }

    #[cfg(unix)]
    #[test]
    fn a_newer_release_is_reported_downloaded_verified_and_swapped_in() {
        let dir = tmp("ok");
        let exe = fake_exe(&dir, "0.2.0");
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let m = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = updater(&m, &exe, Mode::Notify, true);
        let snap = u.check_now();
        assert_eq!((snap["available"].clone(), snap["latest"].clone(), snap["current"].clone()), (json!(true), json!("0.3.0"), json!("0.2.0")));
        assert_eq!(snap["notes"], json!("What is new"));
        assert_eq!(u.apply().unwrap(), "0.3.0");
        assert_eq!(std::fs::read(&exe).unwrap(), new, "the installed file is now the release");
        assert!(!dir.join("ergon.new").exists(), "no staging file is left behind");
        assert_eq!(u.snapshot()["staged"], json!("0.3.0"));
        assert_eq!(u.snapshot()["can_apply"], json!(false), "already staged");
    }

    #[cfg(unix)]
    #[test]
    fn a_bad_checksum_leaves_the_installed_file_alone() {
        let dir = tmp("badsum");
        let exe = fake_exe(&dir, "0.2.0");
        let before = std::fs::read(&exe).unwrap();
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let m = mock("0.3.0", new, Some(sha256_hex(b"something else")), None);
        let u = updater(&m, &exe, Mode::Notify, true);
        u.check_now();
        let e = u.apply().unwrap_err();
        assert!(e.contains("checksum"), "{e}");
        assert_eq!(std::fs::read(&exe).unwrap(), before);
        assert!(!dir.join("ergon.new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_build_that_reports_the_wrong_version_is_not_installed() {
        let dir = tmp("wrongver");
        let exe = fake_exe(&dir, "0.2.0");
        let before = std::fs::read(&exe).unwrap();
        let new = b"#!/bin/sh\necho 'ergon 9.9.9'\n".to_vec();
        let m = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = updater(&m, &exe, Mode::Notify, true);
        u.check_now();
        let e = u.apply().unwrap_err();
        assert!(e.contains("instead of version 0.3.0"), "{e}");
        assert_eq!(std::fs::read(&exe).unwrap(), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_release_without_checksums_a_size_mismatch_and_old_releases_are_refused() {
        let dir = tmp("refuse");
        let exe = fake_exe(&dir, "0.2.0");
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let no_sums = mock("0.3.0", new.clone(), None, None);
        let u = updater(&no_sums, &exe, Mode::Notify, true);
        u.check_now();
        assert!(u.apply().unwrap_err().contains("no checksum"));
        let wrong_size = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), Some(new.len() + 5));
        let u = updater(&wrong_size, &exe, Mode::Notify, true);
        u.check_now();
        assert!(u.apply().unwrap_err().contains("downloaded"));
        let same = mock("0.2.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = updater(&same, &exe, Mode::Notify, true);
        assert_eq!(u.check_now()["available"], json!(false));
        assert!(u.apply().unwrap_err().contains("newest"));
    }

    #[cfg(unix)]
    #[test]
    fn an_unsigned_or_badly_signed_release_is_refused() {
        let dir = tmp("unsigned");
        let exe = fake_exe(&dir, "0.2.0");
        let before = std::fs::read(&exe).unwrap();
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let signing_required = |m: &Mock| Updater::new(Config { allow_unsigned: false, ..updater(m, &exe, Mode::Notify, true).cfg.clone() });
        let unsigned = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = signing_required(&unsigned);
        u.check_now();
        assert!(u.apply().unwrap_err().contains("not signed"));
        // a real bundle, but for another file by another signer
        let other = include_str!("../tests/fixtures/sigstore/cosign_checksums.txt.sigstore.json").to_string();
        let bad = mock_signed("0.3.0", new.clone(), Some(sha256_hex(&new)), None, Some(other));
        let u = signing_required(&bad);
        u.check_now();
        assert!(u.apply().unwrap_err().contains("signature does not check out"));
        assert_eq!(std::fs::read(&exe).unwrap(), before);

        // the real GitHub API never skips the signature, nor takes GitHub's digest alone
        let cfg = Config { api: DEFAULT_API.to_string(), allow_unsigned: true, ..signing_required(&unsigned).cfg.clone() };
        let rel = Release {
            version: "0.3.0".into(),
            url: String::new(),
            notes: String::new(),
            asset_name: asset_name("ergon"),
            asset_url: "https://github.com/o/r/releases/download/v0.3.0/a".into(),
            asset_size: None,
            sums_url: Some("https://github.com/o/r/releases/download/v0.3.0/SHA256SUMS".into()),
            sums_bundle_url: None,
            digest: Some(sha256_hex(&new)),
        };
        assert!(install(&cfg, &rel, &|_| Ok(())).unwrap_err().contains("not signed"));
        let digest_only = Release { sums_url: None, ..rel };
        assert!(install(&cfg, &digest_only, &|_| Ok(())).unwrap_err().contains("no checksum"));
        assert_eq!(std::fs::read(&exe).unwrap(), before);
    }

    #[test]
    fn off_mode_never_calls_out_and_shared_or_dev_installs_never_apply() {
        let dir = tmp("modes");
        let exe = fake_exe(&dir, "0.2.0");
        // No server at all: any network call would error, and off mode records nothing.
        let off = Updater::new(Config { bin: "ergon", current: "0.2.0", repo: "o/r".into(), api: "http://127.0.0.1:1".into(), mode: Mode::Off, exe: exe.clone(), allow_dev: false, may_apply: true, allow_unsigned: true });
        let snap = off.check_now();
        assert_eq!((snap["checked_at"].clone(), snap["error"].clone()), (Value::Null, Value::Null));
        assert!(off.apply().unwrap_err().contains("turned off"));
        let shared = Updater::new(Config { may_apply: false, mode: Mode::Notify, ..off.cfg.clone() });
        assert!(shared.apply().unwrap_err().contains("operator"));
        assert!(shared.restart().unwrap_err().contains("operator"));
        let dev = Updater::new(Config { exe: dir.join("target").join("debug").join("ergon"), mode: Mode::Notify, ..off.cfg.clone() });
        assert_eq!(dev.snapshot()["dev_build"], json!(true));
        assert!(dev.apply().unwrap_err().contains("cargo-built"));
    }

    #[test]
    fn an_unreachable_or_insecure_api_reports_an_error_and_changes_nothing() {
        let dir = tmp("neterr");
        let exe = fake_exe(&dir, "0.2.0");
        let down = Updater::new(Config { bin: "ergon", current: "0.2.0", repo: "o/r".into(), api: "http://127.0.0.1:1".into(), mode: Mode::Notify, exe: exe.clone(), allow_dev: false, may_apply: true, allow_unsigned: true });
        let snap = down.check_now();
        assert!(snap["error"].as_str().unwrap().contains("could not reach"), "{snap}");
        assert_eq!(snap["available"], json!(false));
        let insecure = Updater::new(Config { api: "http://example.com".into(), ..down.cfg.clone() });
        assert!(insecure.check_now()["error"].as_str().unwrap().contains("only https"));
    }

    #[test]
    fn redirects_are_followed_by_hand_and_every_hop_is_checked() {
        let payload = b"payload".to_vec();
        let m = mock("0.3.0", payload.clone(), None, None);
        let base = format!("http://127.0.0.1:{}", m.port);
        assert_eq!(http_get(&format!("{base}/dl/r-rel"), 1000, false).unwrap(), payload, "a relative redirect to an allowed place is followed");
        for p in ["r-file", "r-http"] {
            let e = http_get(&format!("{base}/dl/{p}"), 1000, false).unwrap_err();
            assert!(e.contains("refusing to fetch") || e.contains("does not follow"), "{p}: {e}");
        }
        assert!(http_get(&format!("{base}/dl/r-loop"), 1000, false).unwrap_err().contains("too many redirects"));
    }

    #[test]
    fn the_real_github_api_only_lets_github_hosts_through() {
        for ok in ["https://github.com/o/r/releases/download/v1/x", "https://api.github.com/repos/o/r", "https://objects.githubusercontent.com/x", "https://release-assets.githubusercontent.com/x?sig=1"] {
            assert!(github_host(ok), "{ok}");
        }
        for bad in ["https://evil.example/x", "https://github.com.evil.example/x", "https://notgithub.com/x", "https://githubusercontent.com.evil.example/", "https://evil.example/@github.com/x"] {
            assert!(!github_host(bad), "{bad}");
        }
        // Refused before any request is made.
        assert!(http_get("https://example.com/x", 10, true).unwrap_err().contains("refusing to fetch"));
        assert!(http_get("http://127.0.0.1:1/x", 10, true).unwrap_err().contains("refusing to fetch"));
    }

    #[cfg(unix)]
    #[test]
    fn updating_through_the_real_github_api_refuses_every_other_host() {
        // The rule must be wired in, not only exist: with the default API, an update whose
        // files are anywhere but GitHub is refused before any request, and nothing changes.
        let dir = tmp("ghonly");
        let exe = fake_exe(&dir, "0.2.0");
        let before = std::fs::read(&exe).unwrap();
        let cfg = Config {
            bin: "ergon",
            current: "0.2.0",
            repo: "o/r".to_string(),
            api: DEFAULT_API.to_string(),
            mode: Mode::Notify,
            exe: exe.clone(),
            allow_dev: false,
            may_apply: true,
            allow_unsigned: true,
        };
        let rel = Release {
            version: "0.3.0".into(),
            url: String::new(),
            notes: String::new(),
            asset_name: asset_name("ergon"),
            asset_url: "http://127.0.0.1:1/dl/a".into(),
            asset_size: None,
            sums_url: Some("http://127.0.0.1:1/dl/SHA256SUMS".into()),
            sums_bundle_url: Some("http://127.0.0.1:1/dl/SHA256SUMS.sigstore.json".into()),
            digest: None,
        };
        let e = install(&cfg, &rel, &|_| Ok(())).unwrap_err();
        assert!(e.contains("refusing to fetch"), "{e}");
        assert_eq!(std::fs::read(&exe).unwrap(), before);
    }

    #[cfg(unix)]
    #[test]
    fn two_simultaneous_applies_install_once_and_both_succeed() {
        let dir = tmp("race");
        let exe = fake_exe(&dir, "0.2.0");
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let m = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = Arc::new(updater(&m, &exe, Mode::Notify, true));
        u.check_now();
        let a = { let u = u.clone(); std::thread::spawn(move || u.apply()) };
        let b = { let u = u.clone(); std::thread::spawn(move || u.apply()) };
        assert_eq!(a.join().unwrap().unwrap(), "0.3.0");
        assert_eq!(b.join().unwrap().unwrap(), "0.3.0");
        assert_eq!(std::fs::read(&exe).unwrap(), new);
        assert!(!dir.join("ergon.new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn errors_name_files_never_folders() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tmp("nofolder");
        let sub = dir.join("locked");
        std::fs::create_dir_all(&sub).unwrap();
        let exe = fake_exe(&sub, "0.2.0");
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o555)).unwrap();
        // Root (and some container filesystems) ignore directory write
        // bits, so the "locked folder" this test needs cannot exist there.
        // Probe instead of assuming: if a write still succeeds, the
        // precondition is absent and the test has nothing to prove.
        let probe = sub.join(".write-probe");
        if std::fs::write(&probe, b"").is_ok() {
            let _ = std::fs::remove_file(&probe);
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
            eprintln!("skipping errors_name_files_never_folders: directory permissions are not enforced for this user");
            return;
        }
        let new = b"#!/bin/sh\necho 'ergon 0.3.0'\n".to_vec();
        let m = mock("0.3.0", new.clone(), Some(sha256_hex(&new)), None);
        let u = updater(&m, &exe, Mode::Notify, true);
        u.check_now();
        let e = u.apply().unwrap_err();
        std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(e.contains("cannot write ergon.new"), "{e}");
        assert!(!e.contains("locked") && !e.contains("/tmp") && !e.contains("ergon-upd"), "{e}");
    }

    #[test]
    fn a_management_build_never_follows_the_public_employee_release() {
        assert!(crosses_edition(PUBLIC_REPO, true));
        assert!(crosses_edition(" Cayleb-James2008/ERGON ", true));
        assert!(!crosses_edition(MANAGEMENT_REPO, true));
        assert!(!crosses_edition(PUBLIC_REPO, false));
        assert!(!crosses_edition("o/r", true));
        if cfg!(feature = "management") {
            assert_eq!(default_repo(), MANAGEMENT_REPO);
            let exe = std::env::temp_dir().join("ergon-update-cross-edition-test");
            let up = Updater::new(Config { bin: "ergon", current: "0.1.0", repo: PUBLIC_REPO.into(), api: DEFAULT_API.into(), mode: Mode::Notify, exe, allow_dev: true, may_apply: true, allow_unsigned: false });
            let e = up.apply_authorized().unwrap_err();
            assert!(e.contains("management edition"), "{e}");
            let snap = up.check_now();
            assert!(snap["error"].as_str().unwrap_or("").contains("management edition"), "{snap}");
            assert_eq!(snap["can_apply"], false);
            let mirror = Updater::new(Config { api: "http://127.0.0.1:1".into(), ..up.cfg.clone() });
            assert!(mirror.apply_authorized().unwrap_err().contains("management edition"));
            assert!(mirror.check_now()["error"].as_str().unwrap_or("").contains("management edition"));
        } else {
            assert_eq!(default_repo(), PUBLIC_REPO);
        }
    }

    // ---- keeping the previous program

    const NEW: &[u8] = b"#!/bin/sh\necho 'ergon 0.3.0'\n";

    /// An install as an update leaves it: the new program in place, the one it
    /// replaced beside it, and the new version on trial.
    fn on_trial(name: &str) -> (PathBuf, PathBuf) {
        let dir = tmp(name);
        let exe = fake_exe(&dir, "0.3.0");
        std::fs::write(dir.join("ergon.prev"), "#!/bin/sh\necho 'ergon 0.2.0'\n").unwrap();
        write_record(&exe, &Record { trial: Some(Trial { version: "0.3.0".into(), from: "0.2.0".into(), starts: 0 }), undone: None }).unwrap();
        (dir, exe)
    }

    #[cfg(unix)]
    #[test]
    fn installing_keeps_the_program_it_replaces_even_when_installed_twice() {
        let dir = tmp("keep");
        let exe = fake_exe(&dir, "0.2.0");
        let old = std::fs::read(&exe).unwrap();
        let m = mock("0.3.0", NEW.to_vec(), Some(sha256_hex(NEW)), None);
        updater(&m, &exe, Mode::Notify, true).apply().unwrap();
        assert_eq!(std::fs::read(dir.join("ergon.prev")).unwrap_or_default(), old);
        assert_eq!(read_record(&exe).trial, Some(Trial { version: "0.3.0".into(), from: "0.2.0".into(), starts: 0 }));

        // A newer release installed before any restart keeps the program that is
        // known to work, not the one nobody has run yet.
        let newer = b"#!/bin/sh\necho 'ergon 0.4.0'\n".to_vec();
        let m = mock("0.4.0", newer.clone(), Some(sha256_hex(&newer)), None);
        updater(&m, &exe, Mode::Notify, true).apply().unwrap();
        assert_eq!(std::fs::read(dir.join("ergon.prev")).unwrap_or_default(), old);
        assert_eq!(read_record(&exe).trial.map(|t| (t.version, t.from)), Some(("0.4.0".into(), "0.2.0".into())));
    }

    #[cfg(unix)]
    #[test]
    fn auto_mode_leaves_a_swapped_back_version_to_a_person() {
        let dir = tmp("undone");
        let exe = fake_exe(&dir, "0.2.0");
        let before = std::fs::read(&exe).unwrap();
        write_record(&exe, &Record { trial: None, undone: Some("0.3.0".into()) }).unwrap();
        let m = mock("0.3.0", NEW.to_vec(), Some(sha256_hex(NEW)), None);
        let u = updater(&m, &exe, Mode::Auto, true);
        assert_eq!(u.check_now()["undone"], json!("0.3.0"));
        u.apply_unattended(true).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), before, "not installed again by itself");
        assert_eq!(u.apply().unwrap(), "0.3.0", "a person may still choose it");
        assert_eq!(read_record(&exe).undone, None);
    }

    #[test]
    fn a_version_that_stays_silent_is_swapped_back_without_waiting_for_a_restart() {
        let (_dir, exe) = on_trial("silent");
        let Boot::OnTrial(trial) = boot_guard(&exe, "0.3.0") else { panic!("not on trial") };
        assert!(swap_back_if_silent(&trial, Duration::from_millis(200), || false));
        assert!(std::fs::read_to_string(&exe).unwrap().contains("0.2.0"));
        assert_eq!(read_record(&exe), Record { trial: None, undone: Some("0.3.0".into()) });
    }

    #[test]
    fn a_confirmed_or_stopping_version_is_left_in_place() {
        let (_dir, exe) = on_trial("answered");
        let Boot::OnTrial(trial) = boot_guard(&exe, "0.3.0") else { panic!("not on trial") };
        assert!(!swap_back_if_silent(&trial, Duration::from_millis(200), || true), "asked to stop");
        trial.confirm();
        assert!(!swap_back_if_silent(&trial, Duration::from_millis(200), || false), "it answered");
        assert!(std::fs::read_to_string(&exe).unwrap().contains("0.3.0"));
        assert_eq!(read_record(&exe), Record::default());
    }

    #[test]
    fn a_program_put_there_some_other_way_is_not_on_trial() {
        let (_dir, exe) = on_trial("replaced");
        assert!(matches!(boot_guard(&exe, "0.5.0"), Boot::Normal));
        assert_eq!(read_record(&exe).trial, None);
        assert!(std::fs::read_to_string(&exe).unwrap().contains("0.3.0"), "left as it is");
    }

    #[test]
    fn the_self_check_accepts_only_this_servers_own_certificate() {
        let dir = tmp("pin");
        let (cert, key) = crate::tls::ensure_self_signed_cert(&dir, &[]).unwrap();
        let tls = crate::tls::load_tls_config(&cert, &key, true).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tls.server_config.clone();
        std::thread::spawn(move || {
            for mut sock in listener.incoming().flatten() {
                let mut conn = rustls::ServerConnection::new(server.clone()).unwrap();
                let mut stream = rustls::Stream::new(&mut conn, &mut sock);
                if stream.read(&mut [0u8; 512]).is_ok() {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    let _ = stream.flush();
                }
            }
        });
        assert!(answers_health(addr, Some(&tls.fingerprint_sha256), None));
        assert!(!answers_health(addr, Some(&"0".repeat(64)), None), "someone else's certificate is refused");
        assert!(!answers_health(addr, None, None), "plain HTTP gets no answer from an HTTPS server");
    }

    #[test]
    fn a_refusal_counts_as_answering_and_a_server_error_does_not() {
        for (status, expected) in [("200 OK", true), ("401 Unauthorized", true), ("403 Forbidden", true), ("500 Internal Server Error", false), ("503 Service Unavailable", false)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut sock, _) = listener.accept().unwrap();
                let mut request = [0u8; 512];
                let n = sock.read(&mut request).unwrap();
                let _ = write!(sock, "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                String::from_utf8_lossy(&request[..n]).to_string()
            });
            assert_eq!(answers_health(addr, None, Some("hosting-secret")), expected, "{status}");
            let request = server.join().unwrap();
            assert!(request.starts_with("GET /api/health HTTP/1.1\r\n"), "{request}");
            assert!(request.contains("\r\nX-Ergon-Gate: hosting-secret\r\n"), "{request}");
        }
        let silent = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(!answers_health(silent, None, None), "nothing listening");
    }

    #[test]
    fn small_hours_are_midnight_to_five_on_the_boxs_own_clock() {
        let at = |utc_hour: i64, offset: i64| small_hours((utc_hour * 60 * 60_000) as u64, offset);
        assert!(at(0, 0) && at(4, 0) && !at(5, 0) && !at(14, 0));
        assert!(at(7, -300) && !at(19, -300), "02:00 in New York is quiet, 14:00 is not");
        assert!(at(23, 180) && !at(0, -180), "the offset moves the window");
    }

    #[test]
    fn an_unattended_update_waits_for_a_quiet_hour_when_there_is_work_to_try_it_on_and_skips_a_held_version() {
        let dir = tmp("quiet");
        let exe = dir.join("ergon");
        std::fs::write(&exe, b"x").unwrap();
        let m = Mock { port: 1 };
        let up = updater(&m, &exe, Mode::Auto, true);
        up.state.lock().unwrap().latest = Some(Release { version: "9.9.9".into(), url: String::new(), notes: String::new(), asset_name: String::new(), asset_url: String::new(), asset_size: None, sums_url: None, sums_bundle_url: None, digest: None });
        let data = dir.join("data");
        let work = (0..3).map(|i| json!({"ts": i, "task": format!("Task {i}"), "summary": "done", "files": [], "finished": true, "thread_id": "t"})).collect::<Vec<_>>();
        std::fs::create_dir_all(data.join("people/default")).unwrap();
        std::fs::write(data.join("people.json"), json!({"active": "default", "people": [{"id": "default", "name": "You", "role": ""}]}).to_string()).unwrap();
        std::fs::write(data.join("people/default/work.json"), json!({"entries": work}).to_string()).unwrap();
        up.link_box(&data, Arc::new(Mutex::new(crate::server::LiveModelConfig { model_base_url: "http://127.0.0.1:1".into(), model_id: "m".into(), api_key: None, auto_detected: false })));
        assert_eq!(up.apply_unattended(false), Ok(false), "work to try it on, not a quiet hour: wait");
        up.state.lock().unwrap().held = Some(("9.9.9".into(), "2 of 3 recent tasks got worse: quotes.".into()));
        assert_eq!(up.apply_unattended(false), Ok(true), "a held version is left alone until a person chooses it");
        assert_eq!(up.snapshot()["held"]["line"], json!("2 of 3 recent tasks got worse: quotes."));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
