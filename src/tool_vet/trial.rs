//! Installing a tool into its own folder without running anything of its own.
//!
//! Audit C1: vetting never executes an untrusted package's code. The previous trial started the
//! package's bin as the server user before the AI read verdict, with only a seccomp socket cut-off;
//! the filesystem and `/proc/<ppid>/environ` stayed reachable, so no env scrubbing made that safe.
//! The trial is removed entirely: install (scripts ignored), static checks and the AI code read
//! gate the verdict. A tool first runs only after an administrator approves it (settle-time
//! discovery spawns the approved program, env-scrubbed, to list its tools).

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const INSTALL_SECS: u64 = 240;
const MAX_PARTS: usize = 400;
const KEEP_ENV: &[&str] = &["PATH", "LANG", "LC_ALL", "TMPDIR", "TEMP", "TMP", "SYSTEMROOT", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "NODE_EXTRA_CA_CERTS"];

pub fn locate(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(program)).find(|p| p.is_file())
}

fn clean_env(cmd: &mut Command, home: &Path) {
    cmd.env_clear().env("HOME", home).env("USERPROFILE", home);
    for k in KEEP_ENV {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
}

/// Puts `package@version` and what it needs under `dir`, exactly as npm lists them and without running any of
/// their install scripts. Returns every installed package as (name, version).
pub fn install(dir: &Path, package: &str, version: &str, npm_registry: &str) -> Result<Vec<(String, String)>, String> {
    let npm = locate("npm").ok_or("this computer has no Node.js (npm), which npm tools need")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("could not make {}: {e}", dir.display()))?;
    let home = dir.join(".home");
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let mut cmd = Command::new(npm);
    clean_env(&mut cmd, &home);
    cmd.args(["install", "--ignore-scripts", "--omit=dev", "--omit=optional", "--no-audit", "--no-fund", "--no-update-notifier", "--prefix"])
        .arg(dir)
        .arg(format!("{package}@{version}"))
        .env("npm_config_registry", npm_registry)
        .env("npm_config_cache", home.join("cache"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not start npm: {e}"))?;
    let end = Instant::now() + Duration::from_secs(INSTALL_SECS);
    let status = loop {
        match child.try_wait().map_err(|e| e.to_string())? {
            Some(s) => break s,
            None if Instant::now() > end => {
                let _ = child.kill();
                return Err("installing it took more than four minutes".to_string());
            }
            None => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut s) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut s, &mut err);
        }
        // npm 10 and later write "npm error ...", older ones "npm ERR! ...": the first two lines say what went wrong.
        let why: Vec<&str> = err.lines().filter_map(|l| l.trim().strip_prefix("npm error").or_else(|| l.trim().strip_prefix("npm ERR!"))).map(str::trim).filter(|l| !l.is_empty() && !l.contains("complete log") && !l.contains("log file")).take(2).collect();
        let why: String = why.join("; ").chars().take(200).collect();
        return Err(format!("npm could not install it: {}", if why.is_empty() { "unknown reason" } else { &why }));
    }
    let _ = std::fs::remove_dir_all(&home);
    let parts = parts(dir)?;
    if parts.len() > MAX_PARTS {
        return Err(format!("it needs {} other packages, too many to check", parts.len()));
    }
    Ok(parts)
}

/// Every package the install holds, from the lock file npm wrote.
pub fn parts(dir: &Path) -> Result<Vec<(String, String)>, String> {
    let lock: Value = std::fs::read(dir.join("package-lock.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("npm left no record of what it installed")?;
    Ok(lock["packages"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| !k.is_empty())
        .filter_map(|(k, v)| Some((k.rsplit("node_modules/").next()?.to_string(), v["version"].as_str()?.to_string())))
        .collect())
}

/// The program the installed tool starts: its `bin`, inside its own folder.
pub fn program(dir: &Path, package: &str, bin: &str) -> Result<PathBuf, String> {
    let root = dir.join("node_modules").join(package);
    let p = root.join(bin.trim_start_matches("./"));
    let (real_root, real) = (root.canonicalize().map_err(|_| "it installed no files")?, p.canonicalize().map_err(|_| format!("its program ({bin}) is missing"))?);
    real.starts_with(&real_root).then_some(real).ok_or_else(|| "its program points outside its own folder".to_string())
}
