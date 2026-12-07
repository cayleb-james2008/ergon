//! Ergon updating Ergon (see `docs/SELF-IMPROVEMENT.md`, "Fixes to Ergon itself").
//!
//! A company's agent notices something wrong and says whether it is the company's own matter or
//! Ergon's. Ergon's go, once a company administrator agrees, to the person who runs Ergon (the
//! operator) as a short ticket with no company data in it. There a fix is written as a patch,
//! built and tested in a scratch clone, judged by the operator's rules, and rolled out ring by
//! ring with a health check after each. A ring that fails puts the previous code back.
//!
//! Releases are ordinary files (a release listing, the programs, signed checksums) that the
//! existing updater installs. Undo is a newer release made from the previous code, so devices
//! need nothing new to go back. State is in `<data_dir>/ship/`; every step is in the
//! hash-chained log the improvement loop already keeps. Commands come only from the
//! operator's `config.json`, never from a ticket or a patch.

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::tripwire::sha256_hex;
use crate::Config;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static LOCK: Mutex<()> = Mutex::new(());
/// One build or rollout at a time: they share the release number and the feed.
static BUSY: Mutex<()> = Mutex::new(());

const MAX_PATCH: usize = 40_000;
/// An automatic rule never covers a change larger than this many added plus removed lines.
pub const AUTO_MAX_LINES: usize = 40;
const COMMAND_LIMIT: Duration = Duration::from_secs(45 * 60);

/// Parts of the code whose change always needs the operator's yes and a second confirmation:
/// what keeps people, data and updates safe, what builds and installs, and the checks themselves.
const GUARDED_WORDS: [&str; 18] = ["service", "main.rs", "auth", "update", "ship", "secur", "approv", "backup", "audit", "improve", "tripwire", "sigstore", "secret", "egress", "tls", "session", "sandbox", "two_step"];
const GUARDED_PREFIXES: [&str; 9] = ["src/server/", "deploy/", "packaging/", "windows-installer/", ".github/", "scripts/", "tests/", "build.rs", "dockerfile"];

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// This installation is the one that builds and releases Ergon.
pub fn is_operator() -> bool {
    std::env::var("ERGON_OPERATOR").is_ok_and(|v| v.trim() == "1")
}

pub fn dir(root: &Config) -> PathBuf {
    root.data_dir.join("ship")
}

fn read(root: &Config, name: &str, default: Value) -> Value {
    std::fs::read_to_string(dir(root).join(name)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(default)
}

fn write(root: &Config, name: &str, v: &Value) {
    let _ = std::fs::create_dir_all(dir(root));
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        let _ = atomic_write_bytes_with_mode(&dir(root).join(name), &b, Some(0o600));
    }
}

fn locked<T>(f: impl FnOnce() -> T) -> T {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    f()
}

fn log(root: &Config, event: &str, id: &str, actor: &str, detail: Value) {
    crate::improve::audit(root, &format!("ship:{event}"), id, actor, detail);
}

// ---------------------------------------------------------------- scope

/// Where an improvement belongs. A company's wording, skills, tools and settings are always the
/// company's own. A rough edge in the product is Ergon's only when the agent says so; with no
/// word either way it stays in the company, so nothing leaves by accident.
pub fn scope(kind: &str, claimed: &str) -> &'static str {
    if kind == "app_change" && claimed.trim().eq_ignore_ascii_case("ergon") {
        "ergon"
    } else {
        "company"
    }
}

/// Anything that could say which company or person a ticket came from.
fn private(text: &str, own_terms: &[String]) -> bool {
    // Whole words only, and not the stand-in names every installation starts with.
    let words = |t: &str| format!(" {} ", t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" "));
    let low = words(text);
    contains_secret_pattern(text)
        || contains_host_path(text)
        || text.split_whitespace().any(|w| w.contains('@') && w.contains('.'))
        || text.split(|c: char| !c.is_ascii_digit()).any(|d| d.len() >= 4)
        || own_terms.iter().map(|t| words(t)).filter(|t| t.trim().len() >= 3 && !["you", "admin", "administrator", "owner", "ergon"].contains(&t.trim())).any(|t| low.contains(&t))
}

/// The only thing about a company that ever travels: what is wrong with Ergon, and how often.
pub fn ticket(area: &str, title: &str, why: &str, suggestion: &str, times: usize, own_terms: &[String]) -> Result<Value, String> {
    if [area, title, why, suggestion].iter().any(|t| private(t, own_terms)) {
        return Err("this describes the company or a person, so it stays here; say what Ergon does wrong in general words".into());
    }
    if title.trim().is_empty() || suggestion.trim().is_empty() {
        return Err("a fix needs a title and what would help".into());
    }
    Ok(json!({"area": clip(area, 60), "title": clip(title, 120), "why": clip(why, 600), "suggestion": clip(suggestion, 600), "times": times}))
}

/// Company side: after the company's yes, hand the ticket to the operator over the support
/// connection already configured (signed, like support tickets). Without one it waits in the
/// outbox file.
pub fn send(root: &Config, t: &Value) -> Result<&'static str, String> {
    let body = json!({"ergon_fix": t});
    let mut outbox = read(root, "outbox.json", json!([])).as_array().cloned().unwrap_or_default();
    outbox.push(t.clone());
    write(root, "outbox.json", &json!(outbox));
    log(root, "sent", "", "administrator", json!({"title": s(t, "title")}));
    if is_operator() {
        intake(root, t)?;
        return Ok("filed with Ergon's own fixes here");
    }
    if crate::support_tickets::post_to_hub(&body)? {
        Ok("sent to the Ergon team")
    } else {
        Ok("saved for the Ergon team; no connection to them is set up")
    }
}

// ---------------------------------------------------------------- tickets

pub fn list(root: &Config) -> Vec<Value> {
    read(root, "tickets.json", json!([])).as_array().cloned().unwrap_or_default()
}

pub fn get(root: &Config, id: &str) -> Option<Value> {
    list(root).into_iter().find(|t| s(t, "id") == id)
}

fn update(root: &Config, id: &str, f: impl FnOnce(&mut Value)) -> Result<Value, String> {
    locked(|| {
        let mut all = list(root);
        let t = all.iter_mut().find(|t| s(t, "id") == id).ok_or("no such fix")?;
        f(t);
        let out = t.clone();
        write(root, "tickets.json", &json!(all));
        Ok(out)
    })
}

/// Operator side: a ticket arrives. It is checked again here; the same complaint from many
/// companies is one ticket with a bigger count.
pub fn intake(root: &Config, incoming: &Value) -> Result<Value, String> {
    let times = incoming["times"].as_u64().unwrap_or(1).min(10_000) as usize;
    let t = ticket(s(incoming, "area"), s(incoming, "title"), s(incoming, "why"), s(incoming, "suggestion"), times, &[])?;
    let (out, new) = locked(|| {
        let mut all = list(root);
        let same = all.iter_mut().find(|x| s(x, "title").eq_ignore_ascii_case(s(&t, "title")) && !matches!(s(x, "status"), "rejected" | "undone"));
        let out = match same {
            Some(x) => {
                x["times"] = json!(x["times"].as_u64().unwrap_or(0) + times as u64);
                (x.clone(), false)
            }
            None => {
                if all.len() >= 500 {
                    return Err("the fix list is full".to_string());
                }
                let mut x = t.clone();
                x["id"] = json!(format!("fix-{}-{}", now_millis(), all.len() + 1));
                x["ts"] = json!(now_millis());
                x["status"] = json!("new");
                all.push(x.clone());
                (x, true)
            }
        };
        write(root, "tickets.json", &json!(all));
        Ok(out)
    })?;
    if new {
        log(root, "received", s(&out, "id"), "company", json!({"title": s(&out, "title")}));
    }
    Ok(out)
}

/// The files a unified diff touches and how many lines it adds or removes.
pub fn patch_facts(patch: &str) -> (Vec<String>, usize) {
    // `git apply` drops the first folder of each path whatever it is called (a/, i/, x/), so the rules do too.
    let strip = |p: &str| p.split('\t').next().unwrap_or(p).split_once('/').map_or(p, |(_, rest)| rest).to_string();
    let mut files: Vec<String> = Vec::new();
    let mut lines = 0;
    for l in patch.lines() {
        if let Some(rest) = l.strip_prefix("diff --git ") {
            // Both sides, so a rename out of a guarded folder is still seen.
            for p in rest.split_whitespace() {
                files.push(strip(p));
            }
        } else if let Some(p) = l.strip_prefix("+++ ").or_else(|| l.strip_prefix("--- ")) {
            if p != "/dev/null" {
                files.push(strip(p));
            }
        } else if let Some(p) = l.strip_prefix("rename from ").or_else(|| l.strip_prefix("rename to ")) {
            files.push(p.to_string());
        } else if l.starts_with('+') || l.starts_with('-') {
            lines += 1;
        }
    }
    files.sort();
    files.dedup();
    (files, lines)
}

/// "guarded" (always ask, twice), "low" (words and looks) or "normal".
pub fn risk(files: &[String]) -> &'static str {
    let guarded = |f: &String| {
        let f = f.to_lowercase();
        GUARDED_PREFIXES.iter().any(|p| f.starts_with(p)) || GUARDED_WORDS.iter().any(|w| f.contains(w)) || f.ends_with("cargo.toml") || f.ends_with("cargo.lock") || f.ends_with("package.json") || f.ends_with("package-lock.json")
    };
    if files.is_empty() || files.iter().any(guarded) {
        "guarded"
    } else if files.iter().all(|f| f.ends_with(".md") || f.ends_with(".css")) {
        "low"
    } else {
        "normal"
    }
}

pub fn set_patch(root: &Config, id: &str, patch: &str, actor: &str) -> Result<Value, String> {
    if patch.len() > MAX_PATCH || contains_secret_pattern(patch) {
        return Err("that patch is too large or contains something that looks like a key".into());
    }
    let (files, lines) = patch_facts(patch);
    if files.is_empty() || lines == 0 || patch.contains("GIT binary patch") || files.iter().any(|f| f.contains('"') || f.contains("..")) {
        return Err("that is not a text patch with changes in it".into());
    }
    if !matches!(s(&get(root, id).ok_or("no such fix")?, "status"), "new" | "written" | "failed" | "waiting") {
        return Err("this fix is already approved or finished".into());
    }
    let r = risk(&files);
    let out = update(root, id, |t| {
        t["patch"] = json!(patch);
        t["files"] = json!(files);
        t["lines"] = json!(lines);
        t["risk"] = json!(r);
        t["status"] = json!("written");
        t["result"] = Value::Null;
    })?;
    log(root, "written", id, actor, json!({"files": files.len(), "lines": lines, "risk": r, "sha256": sha256_hex(patch.as_bytes())}));
    Ok(out)
}

// ---------------------------------------------------------------- rules

/// What happens to a tested fix of each risk: "ask" (the default) or "auto". Guarded is not a
/// setting: it always asks.
pub fn policy(root: &Config) -> Value {
    let p = read(root, "policy.json", json!({}));
    let of = |k: &str| if s(&p, k) == "auto" { "auto" } else { "ask" };
    json!({"low": of("low"), "normal": of("normal"), "guarded": "ask"})
}

pub fn set_policy(root: &Config, risk: &str, rule: &str, actor: &str) -> Result<Value, String> {
    if !matches!(risk, "low" | "normal") || !matches!(rule, "ask" | "auto") {
        return Err("rules are: low or normal changes, ask or auto; guarded changes always ask".into());
    }
    locked(|| {
        let mut p = read(root, "policy.json", json!({}));
        p[risk] = json!(rule);
        write(root, "policy.json", &p);
    });
    log(root, "rule", "", actor, json!({"risk": risk, "rule": rule}));
    Ok(policy(root))
}

/// Whether the rules let a tested fix go out without asking.
pub fn automatic(policy: &Value, ticket: &Value) -> bool {
    let r = s(ticket, "risk");
    s(ticket, "status") == "waiting"
        && matches!(r, "low" | "normal")
        && s(policy, r) == "auto"
        && ticket["result"]["passed"] == true
        && ticket["lines"].as_u64().is_some_and(|n| n as usize <= AUTO_MAX_LINES)
}

// ---------------------------------------------------------------- building

fn config(root: &Config) -> Result<Value, String> {
    let c = read(root, "config.json", Value::Null);
    if ["repo", "base", "test", "build", "url"].iter().any(|k| s(&c, k).is_empty()) || c["rings"].as_array().is_none_or(|r| r.is_empty()) {
        return Err("releasing is not set up here: ship/config.json needs repo, base, test, build, url and rings".into());
    }
    Ok(c)
}

/// Runs one of the operator's own commands. The output's tail is kept for the card.
fn run(cmd: &str, cwd: &Path, env: &[(&str, String)], log_path: &Path, runs_patched_code: bool) -> Result<(), String> {
    let out = std::fs::File::create(log_path).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let shell = if cfg!(windows) { ("cmd", "/C") } else { ("sh", "-c") };
    let mut c = Command::new(shell.0);
    c.arg(shell.1).arg(cmd).current_dir(cwd).stdin(Stdio::null()).stdout(out).stderr(err);
    // Building and testing runs code written for a ticket, maybe by a model: it gets none of
    // this server's settings, keys or passwords. Releasing runs only the operator's own
    // commands, which need their sign-ins.
    c.env("GIT_TERMINAL_PROMPT", "0");
    if runs_patched_code {
        c.env_clear().env("GIT_TERMINAL_PROMPT", "0");
        for k in ["PATH", "HOME", "USER", "LOGNAME", "LANG", "LC_ALL", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME", "SystemRoot", "USERPROFILE", "TEMP", "TMP", "ComSpec", "PATHEXT"] {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
    }
    for (k, v) in env {
        c.env(k, v);
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) if st.success() => return Ok(()),
            Ok(Some(st)) => {
                let text = std::fs::read_to_string(log_path).unwrap_or_default();
                let mut tail: Vec<&str> = text.lines().rev().take(6).collect();
                tail.reverse();
                return Err(format!("{st}: {}", clip(&tail.join(" | "), 500)));
            }
            Ok(None) if start.elapsed() > COMMAND_LIMIT => {
                let _ = child.kill();
                return Err("it took too long".to_string());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git").args(args).current_dir(cwd).stdin(Stdio::null()).output().map_err(|e| format!("git: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(format!("git {}: {}", args.first().unwrap_or(&""), clip(String::from_utf8_lossy(&o.stderr).trim(), 300)))
    }
}

/// A fresh clone of the operator's repository at `commit`.
fn clone_at(root: &Config, c: &Value, name: &str, commit: &str) -> Result<PathBuf, String> {
    let work = dir(root).join("work").join(name);
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.parent().unwrap_or(Path::new("."))).map_err(|e| e.to_string())?;
    git(Path::new("."), &["clone", "-q", s(c, "repo"), &work.to_string_lossy()])?;
    git(&work, &["checkout", "-q", "--detach", commit])?;
    Ok(work)
}

/// The commit and version everyone is on: the last release that reached every ring, else `base`.
fn current(root: &Config, c: &Value) -> (String, String) {
    let st = read(root, "state.json", json!({}));
    (st["commit"].as_str().unwrap_or(s(c, "base")).to_string(), s(&st, "version").to_string())
}

/// Gives the clone a version newer than anything released so far, and commits it.
fn stamp(root: &Config, work: &Path, message: &str) -> Result<(String, String), String> {
    let manifest = work.join("Cargo.toml");
    let text = std::fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
    let old = text.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).ok_or("no version in Cargo.toml")?.to_string();
    let in_source = crate::update::parse_version(&old).ok_or("the version is not plain x.y.z")?;
    let released = crate::update::parse_version(s(&read(root, "state.json", json!({})), "last_version"));
    let top = released.map_or(in_source, |r| r.max(in_source));
    let version = format!("{}.{}.{}", top.0, top.1, top.2 + 1);
    let swap = |path: &Path, from: String, to: String| -> Result<(), String> {
        let Ok(t) = std::fs::read_to_string(path) else { return Ok(()) };
        std::fs::write(path, t.replacen(&from, &to, 1)).map_err(|e| e.to_string())
    };
    swap(&manifest, format!("version = \"{old}\""), format!("version = \"{version}\""))?;
    swap(&work.join("Cargo.lock"), format!("name = \"ergon-rs\"\nversion = \"{old}\""), format!("name = \"ergon-rs\"\nversion = \"{version}\""))?;
    git(work, &["add", "-A"])?;
    git(work, &["commit", "-q", "-m", &format!("{message} (v{version})")])?;
    let commit = git(work, &["rev-parse", "HEAD"])?;
    // Kept in the operator's repository: later releases and undo start from it.
    git(work, &["push", "-q", "origin", &format!("HEAD:refs/heads/ship/{version}")])?;
    locked(|| {
        let mut st = read(root, "state.json", json!({}));
        st["last_version"] = json!(version);
        write(root, "state.json", &st);
    });
    Ok((commit, version))
}

fn signing_key(root: &Config) -> Result<ring::signature::Ed25519KeyPair, String> {
    let path = dir(root).join("signing.key");
    let doc = match std::fs::read(&path) {
        Ok(d) => d,
        Err(_) => {
            let d = ring::signature::Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).map_err(|_| "could not make a signing key")?;
            let _ = std::fs::create_dir_all(dir(root));
            atomic_write_bytes_with_mode(&path, d.as_ref(), Some(0o600)).map_err(|e| e.to_string())?;
            d.as_ref().to_vec()
        }
    };
    ring::signature::Ed25519KeyPair::from_pkcs8(&doc).map_err(|_| "the signing key cannot be read".to_string())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// What devices put in `ERGON_UPDATE_PUBKEY`.
pub fn public_key(root: &Config) -> Result<String, String> {
    use ring::signature::KeyPair;
    Ok(hex(signing_key(root)?.public_key().as_ref()))
}

/// Tests and builds the clone, then puts the programs and their signed checksums in the feed.
/// Returns the checksums.
fn build_release(root: &Config, c: &Value, work: &Path, commit: &str, version: &str, test: bool) -> Result<Value, String> {
    let out = dir(root).join("feed").join("files").join(version);
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let out = out.canonicalize().map_err(|e| e.to_string())?;
    let env = [("SHIP_OUT", out.to_string_lossy().to_string()), ("SHIP_VERSION", version.to_string()), ("SHIP_COMMIT", commit.to_string())];
    let logs = dir(root).join("logs");
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    if test {
        run(s(c, "test"), work, &env, &logs.join(format!("{version}-test.log")), true).map_err(|e| format!("the tests failed ({e})"))?;
    }
    run(s(c, "build"), work, &env, &logs.join(format!("{version}-build.log")), true).map_err(|e| format!("the build failed ({e})"))?;
    let mut sums = String::new();
    let mut hashes = serde_json::Map::new();
    let mut names: Vec<PathBuf> = std::fs::read_dir(&out).map_err(|e| e.to_string())?.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.is_file()).collect();
    names.sort();
    for p in names {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with("SHA256SUMS") {
            continue;
        }
        let h = sha256_hex(&std::fs::read(&p).map_err(|e| e.to_string())?);
        sums.push_str(&format!("{h}  {name}\n"));
        hashes.insert(name, json!(h));
    }
    if hashes.is_empty() {
        return Err("the build produced no files".into());
    }
    let sig = signing_key(root)?.sign(sums.as_bytes());
    std::fs::write(out.join("SHA256SUMS"), &sums).map_err(|e| e.to_string())?;
    std::fs::write(out.join("SHA256SUMS.sig"), hex(sig.as_ref())).map_err(|e| e.to_string())?;
    Ok(Value::Object(hashes))
}

/// Applies the patch to the current code, tests and builds it. A pass waits for a yes, unless
/// the rules cover it, in which case it is approved here. Nothing is released by this.
pub fn build(root: &Config, id: &str) -> Result<Value, String> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let c = config(root)?;
    let t = get(root, id).ok_or("no such fix")?;
    if s(&t, "status") != "written" {
        return Err("write the fix first".into());
    }
    update(root, id, |t| t["status"] = json!("building"))?;
    let (from, _) = current(root, &c);
    let made = (|| {
        let work = clone_at(root, &c, id, &from)?;
        let patch = work.with_extension("patch");
        let mut text = s(&t, "patch").to_string();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        std::fs::write(&patch, text).map_err(|e| e.to_string())?;
        let patch = patch.canonicalize().map_err(|e| e.to_string())?;
        git(&work, &["apply", "--whitespace=nowarn", &patch.to_string_lossy()]).map_err(|e| format!("the patch does not fit the current code ({e})"))?;
        let (commit, version) = stamp(root, &work, s(&t, "title"))?;
        let hashes = build_release(root, &c, &work, &commit, &version, true)?;
        Ok::<_, String>(json!({"passed": true, "from": from, "commit": commit, "version": version, "sha256": hashes}))
    })();
    let result = made.unwrap_or_else(|e| json!({"passed": false, "error": e}));
    let passed = result["passed"] == true;
    let out = update(root, id, |t| {
        t["result"] = result.clone();
        t["status"] = json!(if passed { "waiting" } else { "failed" });
    })?;
    log(root, if passed { "tested" } else { "failed" }, id, "system", result);
    if automatic(&policy(root), &out) {
        return decide(root, id, "rule", false);
    }
    Ok(out)
}

fn decide(root: &Config, id: &str, actor: &str, confirmed: bool) -> Result<Value, String> {
    let t = get(root, id).ok_or("no such fix")?;
    if s(&t, "status") != "waiting" {
        return Err(format!("this fix is {}, not waiting for a yes", s(&t, "status")));
    }
    if s(&t, "risk") == "guarded" && !confirmed {
        return Err("this changes a part that keeps Ergon safe (sign-in, updates, backups, approvals or the checks); confirm a second time".into());
    }
    let out = update(root, id, |t| {
        t["status"] = json!("approved");
        t["approved_by"] = json!(actor);
    })?;
    log(root, "approved", id, actor, json!({"commit": t["result"]["commit"], "version": t["result"]["version"]}));
    Ok(out)
}

/// The operator's yes.
pub fn approve(root: &Config, id: &str, actor: &str, confirmed: bool) -> Result<Value, String> {
    decide(root, id, actor, confirmed)
}

pub fn reject(root: &Config, id: &str, actor: &str) -> Result<Value, String> {
    if !matches!(s(&get(root, id).ok_or("no such fix")?, "status"), "new" | "written" | "waiting" | "failed" | "approved") {
        return Err("this fix is already out; use undo".into());
    }
    let out = update(root, id, |t| t["status"] = json!("rejected"))?;
    log(root, "rejected", id, actor, Value::Null);
    Ok(out)
}

// ---------------------------------------------------------------- rolling out

/// Points one ring at a release: the listing the updater asks for, in the shape it expects.
fn publish(root: &Config, c: &Value, ring: &str, version: &str) -> Result<(), String> {
    let feed = dir(root).join("feed");
    let url = s(c, "url").trim_end_matches('/');
    let assets: Vec<Value> = std::fs::read_dir(feed.join("files").join(version))
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            json!({"name": name, "browser_download_url": format!("{url}/files/{version}/{name}"), "size": e.metadata().map(|m| m.len()).unwrap_or(0)})
        })
        .collect();
    let repo = c["release_repo"].as_str().unwrap_or(crate::update::PUBLIC_REPO);
    let at = feed.join(ring).join("repos").join(repo).join("releases");
    std::fs::create_dir_all(&at).map_err(|e| e.to_string())?;
    let listing = json!({"tag_name": format!("v{version}"), "assets": assets});
    atomic_write_bytes_with_mode(&at.join("latest"), listing.to_string().as_bytes(), Some(0o644)).map_err(|e| e.to_string())
}

/// One ring: publish, run its deploy command (if any), then its health check.
fn ring_up(root: &Config, c: &Value, ring: &Value, commit: &str, version: &str) -> Result<(), String> {
    let name = s(ring, "name");
    publish(root, c, name, version)?;
    let env = [("SHIP_RING", name.to_string()), ("SHIP_VERSION", version.to_string()), ("SHIP_COMMIT", commit.to_string())];
    let work = dir(root).join("work");
    let logs = dir(root).join("logs");
    for step in ["deploy", "health"] {
        if !s(ring, step).is_empty() {
            run(s(ring, step), &work, &env, &logs.join(format!("{version}-{name}-{step}.log")), false).map_err(|e| format!("{name}: {step} failed ({e})"))?;
        } else if step == "health" {
            return Err(format!("{name}: no health check is set up, so it cannot be trusted"));
        }
    }
    Ok(())
}

/// Sends an approved fix out ring by ring. The first ring that fails stops it and puts the
/// previous code back on every ring reached.
pub fn roll_out(root: &Config, id: &str) -> Result<Value, String> {
    let result = {
        let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
        let c = config(root)?;
        let t = get(root, id).ok_or("no such fix")?;
        if s(&t, "status") != "approved" {
            return Err("a fix goes out only after a yes".into());
        }
        let (commit, version) = (s(&t["result"], "commit").to_string(), s(&t["result"], "version").to_string());
        if current(root, &c).0 != s(&t["result"], "from") {
            update(root, id, |t| t["status"] = json!("written"))?;
            return Err("another release went out since this was tested; build it again".into());
        }
        // What goes out must be what was tested.
        for (name, h) in t["result"]["sha256"].as_object().into_iter().flatten() {
            let bytes = std::fs::read(dir(root).join("feed").join("files").join(&version).join(name)).map_err(|e| e.to_string())?;
            if Some(sha256_hex(&bytes).as_str()) != h.as_str() {
                return Err(format!("{name} changed after it was tested; nothing was released"));
            }
        }
        update(root, id, |t| t["status"] = json!("rolling"))?;
        let mut reached: Vec<String> = Vec::new();
        let mut failure = None;
        for ring in c["rings"].as_array().into_iter().flatten() {
            reached.push(s(ring, "name").to_string());
            update(root, id, |t| t["reached"] = json!(reached))?;
            match ring_up(root, &c, ring, &commit, &version) {
                Ok(()) => log(root, "ring-ok", id, "system", json!({"ring": s(ring, "name"), "version": version})),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        failure
    };
    match result {
        None => {
            let t = get(root, id).ok_or("no such fix")?;
            locked(|| {
                let mut st = read(root, "state.json", json!({}));
                st["commit"] = t["result"]["commit"].clone();
                st["version"] = t["result"]["version"].clone();
                st["last_fix"] = json!(id);
                write(root, "state.json", &st);
            });
            let out = update(root, id, |t| t["status"] = json!("live"))?;
            log(root, "live", id, "system", json!({"version": t["result"]["version"]}));
            Ok(out)
        }
        Some(e) => {
            log(root, "ring-failed", id, "system", json!({"error": e}));
            undo(root, id, "health check", &e)
        }
    }
}

/// Puts the previous code back, as a newer release, on every ring this fix reached.
pub fn undo(root: &Config, id: &str, actor: &str, reason: &str) -> Result<Value, String> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let c = config(root)?;
    let t = get(root, id).ok_or("no such fix")?;
    let st = read(root, "state.json", json!({}));
    let newest = s(&st, "last_fix") == id;
    if !matches!(s(&t, "status"), "rolling" | "live" | "undoing" | "undo failed") || (s(&t, "status") == "live" && !newest) {
        return Err("only the newest released fix can be undone in one step".into());
    }
    update(root, id, |t| t["status"] = json!("undoing"))?;
    let from = s(&t["result"], "from").to_string();
    let reached: Vec<&str> = t["reached"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let done = (|| {
        let work = clone_at(root, &c, &format!("{id}-undo"), s(&t["result"], "commit"))?;
        // The previous code exactly, under a newer version number.
        git(&work, &["read-tree", "-u", "--reset", &from])?;
        let (commit, version) = stamp(root, &work, &format!("Undo: {}", s(&t, "title")))?;
        build_release(root, &c, &work, &commit, &version, false)?;
        let mut failed = Vec::new();
        for ring in c["rings"].as_array().into_iter().flatten().filter(|r| reached.contains(&s(r, "name"))) {
            if let Err(e) = ring_up(root, &c, ring, &commit, &version) {
                failed.push(e);
            }
        }
        // Rings never reached must not be offered the bad version either.
        locked(|| {
            let mut st = read(root, "state.json", json!({}));
            st["commit"] = json!(commit);
            st["version"] = json!(version);
            st["last_fix"] = Value::Null;
            write(root, "state.json", &st);
        });
        if failed.is_empty() {
            Ok(version)
        } else {
            Err(failed.join("; "))
        }
    })();
    let ok = done.is_ok();
    let note = match &done {
        Ok(v) => json!({"reason": clip(reason, 400), "undo_version": v, "rings": reached}),
        Err(e) => json!({"reason": clip(reason, 400), "error": e, "rings": reached}),
    };
    let out = update(root, id, |t| {
        t["status"] = json!(if ok { "undone" } else { "undo failed" });
        t["undo"] = note.clone();
    })?;
    log(root, if ok { "undone" } else { "undo-failed" }, id, actor, note);
    Ok(out)
}

// ---------------------------------------------------------------- writing the fix

/// Asks the model for one small edit, given the ticket and the lines of the code that mention
/// what it complains about, and turns the answer into a patch. `ask(system, user)`.
pub fn draft(root: &Config, id: &str, ask: &dyn Fn(&str, &str) -> Result<String, String>) -> Result<Value, String> {
    let _one = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    let c = config(root)?;
    let t = get(root, id).ok_or("no such fix")?;
    let work = clone_at(root, &c, &format!("{id}-draft"), &current(root, &c).0)?;
    // Phrases in quotes are what the person saw on screen: the surest way to the right line.
    let all = format!("{} \n {} \n {}", s(&t, "title"), s(&t, "why"), s(&t, "suggestion"));
    let quoted: Vec<&str> = all.split(['"', '“', '”']).skip(1).step_by(2).filter(|q| q.len() >= 6).collect();
    let mut found = String::new();
    for q in quoted.iter().take(4) {
        if let Ok(hits) = git(&work, &["grep", "-n", "-F", "-e", q, "--", "src", "frontend/src", "catalog"]) {
            for h in hits.lines().take(6) {
                found.push_str(&clip(h, 400));
                found.push('\n');
            }
        }
    }
    if found.is_empty() {
        return Err("nothing in the code matches what the ticket quotes; write the patch by hand".into());
    }
    let system = "You fix one small problem in a program. Answer with only a JSON object {\"file\": \"path\", \"find\": \"text copied exactly from one line of that file\", \"replace\": \"the new text\"}. Change as little as possible.";
    let user = format!("Problem: {}\n{}\nWhat would help: {}\n\nLines of the code (path:line:text):\n{found}", s(&t, "title"), s(&t, "why"), s(&t, "suggestion"));
    let answer = ask(system, &user)?;
    let json_part = answer.find('{').and_then(|a| answer.rfind('}').map(|b| &answer[a..=b])).ok_or("the model did not answer with an edit")?;
    let edit: Value = serde_json::from_str(json_part).map_err(|_| "the model's edit could not be read")?;
    let (file, find, replace) = (s(&edit, "file"), s(&edit, "find"), s(&edit, "replace"));
    if file.contains("..") || !found.lines().any(|l| l.starts_with(&format!("{file}:"))) || find.is_empty() {
        return Err("the model chose a file the search did not show".into());
    }
    let path = work.join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    if text.matches(find).count() != 1 {
        return Err("the text to replace is not there exactly once".into());
    }
    std::fs::write(&path, text.replacen(find, replace, 1)).map_err(|e| e.to_string())?;
    let o = Command::new("git").args(["diff", "--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/"]).current_dir(&work).output().map_err(|e| e.to_string())?;
    drop(_one);
    set_patch(root, id, &String::from_utf8_lossy(&o.stdout), "model")
}

/// Everything the operator's page shows.
pub fn overview(root: &Config) -> Value {
    let st = read(root, "state.json", json!({}));
    let tickets: Vec<Value> = list(root).into_iter().rev().take(50).collect();
    json!({"operator": true, "tickets": tickets, "policy": policy(root), "version": st["version"], "auto_max_lines": AUTO_MAX_LINES, "public_key": public_key(root).ok(), "audit_ok": crate::improve::verify_audit(root)})
}
