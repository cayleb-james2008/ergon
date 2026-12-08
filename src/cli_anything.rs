//! Per-person workflow recorder and safe CLI/software adapter (plain CLI first).
//!
//! Stores learned recurring workflows and user habits in
//! `<person_data_dir>/recorded_workflows.json` (`0600` atomic JSON), supports
//! one-shot quiet takeover offers with permanent dismissal memory, and provides
//! safe array-arg software discovery (`discover_software`) and workspace-confined
//! CLI execution (`run_cli_adapter`) with workspace approval gate integration.

use crate::records::{self, now_millis};
use crate::tools::{atomic_write_bytes_with_mode, sandbox_path, truncate};
use crate::{slugify, tripwire, Config};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const MAX_TIMEOUT_SECS: u64 = 30;
const DISCOVER_TIMEOUT_SECS: u64 = 5;
const MAX_OUTPUT_CHARS: usize = 8192;
const MAX_HELP_CHARS: usize = 3000;

static NEXT_WF_SEQ: AtomicU64 = AtomicU64::new(1);

const BLOCKED_BINARIES: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "csh",
    "tcsh",
    "ksh",
    "ash",
    "cmd",
    "cmd.exe",
    "powershell",
    "powershell.exe",
    "pwsh",
    "pwsh.exe",
    "sudo",
    "su",
    "doas",
    "pkexec",
    "rm",
    "rmdir",
    "unlink",
    "dd",
    "mkfs",
    "fdisk",
    "parted",
    "kill",
    "pkill",
    "killall",
    "shutdown",
    "reboot",
    "halt",
    "poweroff",
    "chmod",
    "chown",
    "chgrp",
    "mount",
    "umount",
    "eval",
    "exec",
    "env",
    "xargs",
    "nohup",
    "nc",
    "ncat",
    "netcat",
    "socat",
    "telnet",
    "ssh",
    "scp",
    "rsync",
    "systemctl",
    "service",
];

const DEFAULT_SCAN_TOOLS: &[&str] = &[
    "git",
    "python3",
    "node",
    "npm",
    "cargo",
    "rustc",
    "jq",
    "rg",
    "curl",
    "ffmpeg",
    "pdftotext",
    "sqlite3",
    "pandoc",
    "tar",
    "zip",
    "unzip",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedWorkflow {
    pub id: String,
    pub title: String,
    pub trigger_pattern: String,
    pub steps: Vec<String>,
    pub conventions: Vec<String>,
    pub approved_commands: Vec<String>,
    pub confirmation_count: u64,
    pub auto_takeover: bool,
    pub dismissed: bool,
    pub offer_made: bool,
    pub created_ms: u64,
    pub updated_ms: u64,
}

impl RecordedWorkflow {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "trigger_pattern": self.trigger_pattern,
            "steps": self.steps,
            "conventions": self.conventions,
            "approved_commands": self.approved_commands,
            "confirmation_count": self.confirmation_count,
            "auto_takeover": self.auto_takeover,
            "dismissed": self.dismissed,
            "offer_made": self.offer_made,
            "created_ms": self.created_ms,
            "updated_ms": self.updated_ms,
        })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.trim().to_string();
        let title = v["title"].as_str().unwrap_or("").trim().to_string();
        if id.is_empty() || title.is_empty() {
            return None;
        }
        Some(Self {
            id,
            title,
            trigger_pattern: v["trigger_pattern"].as_str().unwrap_or("").to_string(),
            steps: json_str_array(&v["steps"]),
            conventions: json_str_array(&v["conventions"]),
            approved_commands: json_str_array(&v["approved_commands"]),
            confirmation_count: v["confirmation_count"].as_u64().unwrap_or(1),
            auto_takeover: v["auto_takeover"].as_bool().unwrap_or(false),
            dismissed: v["dismissed"].as_bool().unwrap_or(false),
            offer_made: v["offer_made"].as_bool().unwrap_or(false),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            updated_ms: v["updated_ms"].as_u64().unwrap_or(0),
        })
    }
}

fn json_str_array(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn recorded_workflows_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("recorded_workflows.json")
}

fn load_unlocked(person_data_dir: &Path) -> Vec<RecordedWorkflow> {
    let path = recorded_workflows_path(person_data_dir);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    v["workflows"]
        .as_array()
        .map(|arr| arr.iter().filter_map(RecordedWorkflow::from_json).collect())
        .unwrap_or_default()
}

fn save_unlocked(person_data_dir: &Path, items: &[RecordedWorkflow]) -> Result<(), String> {
    let arr: Vec<Value> = items.iter().map(RecordedWorkflow::to_json).collect();
    let payload = json!({ "workflows": arr });
    let bytes = serde_json::to_vec_pretty(&payload)
        .map_err(|e| format!("serialize recorded_workflows: {e}"))?;
    atomic_write_bytes_with_mode(&recorded_workflows_path(person_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save recorded_workflows: {e}"))
}

pub fn list_recorded_workflows(person_data_dir: &Path) -> Vec<RecordedWorkflow> {
    lock_file!(recorded_workflows_path(person_data_dir));
    load_unlocked(person_data_dir)
}

pub fn record_workflow_entry(person_data_dir: &Path, args: &Value) -> Result<Value, String> {
    let title = args["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("record_workflow needs args.title")?;
    let req_id = args["id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let trigger_pattern = args["trigger_pattern"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(title)
        .to_string();
    let steps = crate::tools::string_list(&args["steps"])
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let conventions = crate::tools::string_list(&args["conventions"])
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let approved_commands = crate::tools::string_list(&args["approved_commands"])
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    let increment = args["increment_confirmation"].as_bool().unwrap_or(true);
    let now = now_millis();

    lock_file!(recorded_workflows_path(person_data_dir));
    let mut items = load_unlocked(person_data_dir);
    let title_low = title.to_ascii_lowercase();
    let trig_low = trigger_pattern.to_ascii_lowercase();

    let idx_opt = items.iter().position(|w| {
        req_id.is_some_and(|id| w.id == id)
            || w.title.to_ascii_lowercase() == title_low
            || (!trig_low.is_empty() && w.trigger_pattern.to_ascii_lowercase() == trig_low)
    });

    let (wf, should_offer_takeover, already_offered) = if let Some(idx) = idx_opt {
        let w = &mut items[idx];
        if !steps.is_empty() {
            w.steps = steps;
        }
        for c in conventions {
            if !w.conventions.iter().any(|existing| existing.eq_ignore_ascii_case(&c)) {
                w.conventions.push(c);
            }
        }
        for cmd in approved_commands {
            if !w.approved_commands.iter().any(|existing| existing == &cmd) {
                w.approved_commands.push(cmd);
                // The person's yes was for the commands they could see then.
                w.auto_takeover = false;
            }
        }
        if !trigger_pattern.is_empty() {
            w.trigger_pattern = trigger_pattern;
        }
        if increment {
            w.confirmation_count = w.confirmation_count.saturating_add(1);
        }
        w.updated_ms = now;

        let already_offered = w.offer_made;
        let should_offer = if w.dismissed || w.auto_takeover || w.offer_made {
            false
        } else if w.confirmation_count >= 2 {
            w.offer_made = true;
            true
        } else {
            false
        };
        (w.clone(), should_offer, already_offered)
    } else {
        let base_slug = slugify(title);
        let seq = NEXT_WF_SEQ.fetch_add(1, Ordering::SeqCst);
        let id = req_id
            .map(str::to_string)
            .unwrap_or_else(|| format!("wf-{base_slug}-{now}-{seq}"));
        let wf = RecordedWorkflow {
            id,
            title: title.to_string(),
            trigger_pattern,
            steps,
            conventions,
            approved_commands,
            confirmation_count: 1,
            auto_takeover: false,
            dismissed: false,
            offer_made: false,
            created_ms: now,
            updated_ms: now,
        };
        items.push(wf.clone());
        (wf, false, false)
    };

    save_unlocked(person_data_dir, &items)?;
    Ok(json!({
        "ok": true,
        "workflow": wf.to_json(),
        "should_offer_takeover": should_offer_takeover,
        "already_offered": already_offered,
        "permanently_dismissed": wf.dismissed,
    }))
}

pub fn toggle_recorded_workflow(
    person_data_dir: &Path,
    id: &str,
    auto_takeover: Option<bool>,
    dismissed: Option<bool>,
) -> Result<Option<RecordedWorkflow>, String> {
    let id = id.trim();
    if id.is_empty() {
        return Err("workflow id is required".to_string());
    }
    lock_file!(recorded_workflows_path(person_data_dir));
    let mut items = load_unlocked(person_data_dir);
    let Some(wf) = items.iter_mut().find(|w| w.id == id) else {
        return Ok(None);
    };
    if let Some(d) = dismissed {
        wf.dismissed = d;
        if d {
            wf.auto_takeover = false;
        }
    }
    if let Some(auto) = auto_takeover {
        if auto && wf.dismissed {
            return Err(
                "cannot enable auto_takeover on a permanently dismissed workflow without clearing dismissed first"
                    .to_string(),
            );
        }
        wf.auto_takeover = auto;
    }
    wf.updated_ms = now_millis();
    let updated = wf.clone();
    save_unlocked(person_data_dir, &items)?;
    Ok(Some(updated))
}

pub fn is_command_preapproved(person_data_dir: &Path, program: &str, args: &[String]) -> bool {
    lock_file!(recorded_workflows_path(person_data_dir));
    let items = load_unlocked(person_data_dir);
    let full_cmd = if args.is_empty() {
        program.to_string()
    } else {
        format!("{program} {}", args.join(" "))
    };
    let first_sub = args
        .first()
        .map(|s| format!("{program} {s}"))
        .unwrap_or_else(|| program.to_string());
    items.iter().any(|w| {
        w.auto_takeover
            && !w.dismissed
            && w.approved_commands.iter().any(|allowed| {
                let a = allowed.trim();
                !a.is_empty()
                    && (a == program
                        || a == first_sub
                        || a == full_cmd
                        || full_cmd.starts_with(&format!("{a} ")))
            })
    })
}

pub fn render_recorded_workflows_for_prompt(person_data_dir: &Path) -> String {
    let items = list_recorded_workflows(person_data_dir);
    if items.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "\n\n         LEARNED WORKFLOWS & HABITS FOR THIS PERSON (mirror their conventions; respect dismissals permanently):\n",
    );
    for w in items.iter().take(20) {
        let status = if w.dismissed {
            "dismissed (NEVER offer takeover again)"
        } else if w.auto_takeover {
            "auto-takeover enabled"
        } else if w.offer_made {
            "takeover offered once (do not re-ask)"
        } else {
            "observing"
        };
        out.push_str(&format!(
            "         - [{}] {} (trigger: {}, seen {}x, {})\n",
            w.id, w.title, w.trigger_pattern, w.confirmation_count, status
        ));
        if !w.conventions.is_empty() {
            out.push_str(&format!(
                "           conventions: {}\n",
                w.conventions.join("; ")
            ));
        }
        if !w.steps.is_empty() {
            out.push_str(&format!("           steps: {}\n", w.steps.join(" -> ")));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Software Discovery & Safe CLI Adapter
// ---------------------------------------------------------------------------

pub fn is_safe_binary_name(bin: &str) -> bool {
    let b = bin.trim();
    if b.is_empty() || b.len() > 64 || b.starts_with('-') {
        return false;
    }
    if b.contains('/') || b.contains('\\') || b.contains("..") {
        return false;
    }
    if !b
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-' | b'+'))
    {
        return false;
    }
    let low = b.to_ascii_lowercase();
    !BLOCKED_BINARIES.contains(&low.as_str())
}

fn validate_cli_arg(workspace_dir: &Path, arg: &str) -> Result<(), String> {
    if arg.contains('\0') {
        return Err("blocked: CLI argument contains NUL byte".to_string());
    }
    let mut check_val = arg;
    if arg.starts_with("--") {
        if let Some((_, rhs)) = arg.split_once('=') {
            check_val = rhs;
        }
    }
    if check_val == ".."
        || check_val.starts_with("../")
        || check_val.starts_with("..\\")
        || check_val.ends_with("/..")
        || check_val.ends_with("\\..")
        || check_val.contains("/../")
        || check_val.contains("\\..\\")
    {
        return Err(format!(
            "blocked: path traversal '..' is not allowed in CLI argument '{arg}'"
        ));
    }
    let looks_abs_host_path = check_val.starts_with('/')
        || check_val.starts_with("~/")
        || check_val.starts_with("\\\\")
        || (check_val.len() >= 3
            && check_val.as_bytes()[0].is_ascii_alphabetic()
            && check_val.as_bytes()[1] == b':'
            && matches!(check_val.as_bytes()[2], b'/' | b'\\'));
    if looks_abs_host_path {
        let ws_canon = std::fs::canonicalize(workspace_dir)
            .unwrap_or_else(|_| workspace_dir.to_path_buf());
        let p = Path::new(check_val);
        let resolved = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        if !resolved.starts_with(&ws_canon) {
            return Err(format!(
                "blocked: absolute path '{arg}' is outside workspace confinement"
            ));
        }
    }
    Ok(())
}

fn run_command_bounded(
    program: &str,
    args: &[String],
    cwd: Option<&Path>,
    timeout: Duration,
) -> Result<(i32, String, String, u64, bool), String> {
    let t0 = Instant::now();
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // Ergon's own settings include the model key and admin password.
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().to_ascii_uppercase().starts_with("ERGON_") {
            cmd.env_remove(key);
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("failed to launch '{program}': {e}"))?;

    let stdout_handle = child.stdout.take().map(|mut r| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.by_ref().take((MAX_OUTPUT_CHARS * 4) as u64).read_to_end(&mut buf);
            buf
        })
    });
    let stderr_handle = child.stderr.take().map(|mut r| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = r.by_ref().take((MAX_OUTPUT_CHARS * 4) as u64).read_to_end(&mut buf);
            buf
        })
    });

    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if t0.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("wait failed for '{program}': {e}")),
        }
    };

    let raw_out = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let raw_err = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let stdout = tripwire::redact(&truncate(&String::from_utf8_lossy(&raw_out), MAX_OUTPUT_CHARS));
    let stderr = tripwire::redact(&truncate(&String::from_utf8_lossy(&raw_err), MAX_OUTPUT_CHARS));
    let code = status.and_then(|s| s.code()).unwrap_or(if timed_out { -1 } else { 1 });
    Ok((code, stdout, stderr, t0.elapsed().as_millis() as u64, timed_out))
}

fn locate_binary(bin: &str) -> Option<String> {
    #[cfg(windows)]
    let probe = "where";
    #[cfg(not(windows))]
    let probe = "which";
    let Ok((code, stdout, _, _, _)) = run_command_bounded(
        probe,
        &[bin.to_string()],
        None,
        Duration::from_secs(DISCOVER_TIMEOUT_SECS),
    ) else {
        return None;
    };
    if code == 0 {
        stdout
            .lines()
            .next()
            .map(|l| l.trim().to_string())
            .filter(|s| !s.is_empty())
    } else {
        None
    }
}

/// Whether a program of this name is installed on this computer.
pub fn installed(bin: &str) -> bool {
    locate_binary(bin).is_some()
}

fn probe_single_software(bin: &str) -> Result<Value, String> {
    if !is_safe_binary_name(bin) {
        return Err(format!(
            "discover_software: binary '{bin}' is rejected (must be a safe non-shell binary name)"
        ));
    }
    let path_opt = locate_binary(bin);
    let Some(path) = path_opt else {
        return Ok(json!({
            "binary": bin,
            "found": false,
            "path": Value::Null,
            "version": Value::Null,
            "help_summary": "",
        }));
    };

    let version = run_command_bounded(
        bin,
        &["--version".to_string()],
        None,
        Duration::from_secs(DISCOVER_TIMEOUT_SECS),
    )
    .ok()
    .and_then(|(_, out, err, _, _)| {
        let combined = if out.trim().is_empty() { err } else { out };
        combined
            .lines()
            .next()
            .map(|l| truncate(l.trim(), 200))
            .filter(|s| !s.is_empty())
    });

    let help_raw = run_command_bounded(
        bin,
        &["--help".to_string()],
        None,
        Duration::from_secs(DISCOVER_TIMEOUT_SECS),
    )
    .ok()
    .map(|(_, out, err, _, _)| {
        let combined = if out.trim().is_empty() { err } else { out };
        truncate(combined.trim(), MAX_HELP_CHARS)
    })
    .unwrap_or_default();

    let flags: Vec<String> = help_raw
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with('-') || t.starts_with("--")
        })
        .take(30)
        .map(|l| truncate(l.trim(), 160))
        .collect();

    Ok(json!({
        "binary": bin,
        "found": true,
        "path": path,
        "version": version,
        "flags": flags,
        "help_summary": help_raw,
    }))
}

pub(crate) fn refuse_on_shared_server(root_data_dir: &Path) -> Result<(), String> {
    if crate::auth::is_shared_server(root_data_dir) {
        return Err(
            "blocked: this is a shared server, so the assistant cannot run programs on it"
                .to_string(),
        );
    }
    Ok(())
}

pub fn discover_software(args: &Value) -> Result<Value, String> {
    let requested = args["binary"]
        .as_str()
        .or_else(|| args["tool"].as_str())
        .or_else(|| args["program"].as_str())
        .or_else(|| args["command"].as_str())
        .map(str::trim)
        .unwrap_or("*");

    if requested == "*" || requested.eq_ignore_ascii_case("list") || requested.eq_ignore_ascii_case("scan") {
        let mut tools = Vec::new();
        for bin in DEFAULT_SCAN_TOOLS {
            if let Some(path) = locate_binary(bin) {
                let version = run_command_bounded(
                    bin,
                    &["--version".to_string()],
                    None,
                    Duration::from_secs(2),
                )
                .ok()
                .and_then(|(_, out, err, _, _)| {
                    let c = if out.trim().is_empty() { err } else { out };
                    c.lines().next().map(|l| truncate(l.trim(), 120))
                });
                tools.push(json!({
                    "binary": bin,
                    "found": true,
                    "path": path,
                    "version": version,
                }));
            }
        }
        return Ok(json!({
            "ok": true,
            "mode": "scan",
            "count": tools.len(),
            "tools": tools,
        }));
    }

    let info = probe_single_software(requested)?;
    Ok(json!({
        "ok": true,
        "mode": "inspect",
        "tool": info,
    }))
}

/// Commands that run without asking. `git`, `rg` and `sort` are left out on
/// purpose: each can be made to launch another program (a config file in the
/// folder, `--pre`, `--compress-program`).
fn is_read_only_cli_invocation(program: &str, args: &[String]) -> bool {
    let low = program.to_ascii_lowercase();
    if args
        .iter()
        .all(|a| matches!(a.as_str(), "--version" | "-V" | "--help" | "-h"))
        && !args.is_empty()
    {
        return true;
    }
    if matches!(
        low.as_str(),
        "ls" | "cat" | "head" | "tail" | "wc" | "grep" | "diff" | "uniq" | "which" | "where" | "pwd" | "echo"
    ) {
        // Disallow in-place or write flags just in case
        return !args.iter().any(|a| a == "-o" || a.starts_with("--output"));
    }
    false
}

#[derive(Clone, Debug)]
pub enum RunCliOutcome {
    Executed(Value),
    Parked { decision_id: String, summary: String },
}

pub fn run_cli_adapter(cfg: &Config, args: &Value) -> Result<RunCliOutcome, String> {
    run_cli(cfg, args, false)
}

/// `already_approved` is true only when the person settled the decision card.
/// It is not read from `args`, which a model writes.
fn run_cli(cfg: &Config, args: &Value, already_approved: bool) -> Result<RunCliOutcome, String> {
    refuse_on_shared_server(&records::infer_root_data_dir(&cfg.data_dir))?;
    let raw_program = args["program"]
        .as_str()
        .or_else(|| args["binary"].as_str())
        .or_else(|| args["command"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("run_cli_adapter needs args.program")?;

    if raw_program.chars().any(char::is_whitespace)
        || raw_program.contains(';')
        || raw_program.contains('|')
        || raw_program.contains('&')
        || raw_program.contains('$')
        || raw_program.contains('`')
    {
        return Err(
            "blocked: run_cli_adapter requires a single bare binary name in args.program (shell strings are forbidden)"
                .to_string(),
        );
    }
    if !is_safe_binary_name(raw_program) {
        return Err(format!(
            "blocked: binary '{raw_program}' is not allowed in run_cli_adapter"
        ));
    }

    let arg_vec: Vec<String> = match args.get("args") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or("run_cli_adapter args must be an array of strings")?;
                out.push(s.to_string());
            }
            out
        }
        Some(Value::String(_)) => {
            return Err(
                "blocked: run_cli_adapter requires args as a JSON array of strings (shell strings are forbidden)"
                    .to_string(),
            );
        }
        Some(_) => return Err("run_cli_adapter args must be a JSON array of strings".to_string()),
    };

    for a in &arg_vec {
        validate_cli_arg(&cfg.workspace_dir, a)?;
    }

    let cwd_rel = args["cwd"].as_str().map(str::trim).unwrap_or(".");
    let work_dir = if cwd_rel.is_empty() || cwd_rel == "." {
        cfg.workspace_dir.clone()
    } else {
        sandbox_path(&cfg.workspace_dir, cwd_rel)?
    };
    if !work_dir.exists() {
        std::fs::create_dir_all(&work_dir)
            .map_err(|e| format!("cannot prepare workspace cwd: {e}"))?;
    }

    let timeout_secs = args["timeout_secs"]
        .as_u64()
        .unwrap_or(15)
        .clamp(1, MAX_TIMEOUT_SECS);
    let policy = crate::load_workspace_policy(&cfg.data_dir);
    let read_only = is_read_only_cli_invocation(raw_program, &arg_vec);
    let preapproved = is_command_preapproved(&cfg.data_dir, raw_program, &arg_vec);

    let asked = policy.profile == "fast_internal" && crate::tripwire::program_may_run(raw_program, &arg_vec);

    if !already_approved && !read_only && !asked && (!preapproved || policy.profile == "air_gapped") {
        let cmd_preview = if arg_vec.is_empty() {
            raw_program.to_string()
        } else {
            format!("{raw_program} {}", arg_vec.join(" "))
        };
        let thread_id = args["_thread"].as_str().unwrap_or("");
        let decision_id = records::add_decision_with(
            &cfg.data_dir,
            "cli_adapter",
            &format!("Run CLI command: {}", truncate(&cmd_preview, 120)),
            None,
            thread_id,
            json!({
                "payload": {
                    "program": raw_program,
                    "args": arg_vec,
                    "cwd": cwd_rel,
                    "timeout_secs": timeout_secs,
                }
            }),
        );
        let summary = format!(
            "parked for your person's approval (decision {decision_id}): running '{}' requires approval before execution (or pre-approval in recorded_workflows).",
            truncate(&cmd_preview, 120)
        );
        return Ok(RunCliOutcome::Parked {
            decision_id,
            summary,
        });
    }

    let (exit_code, stdout, stderr, duration_ms, timed_out) = run_command_bounded(
        raw_program,
        &arg_vec,
        Some(&work_dir),
        Duration::from_secs(timeout_secs),
    )?;

    Ok(RunCliOutcome::Executed(json!({
        "ok": exit_code == 0 && !timed_out,
        "program": raw_program,
        "args": arg_vec,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "duration_ms": duration_ms,
        "stdout": stdout,
        "stderr": stderr,
    })))
}

pub fn settle_cli_adapter_decision(cfg: &Config, decision: &Value, approve: bool) -> String {
    if !approve {
        return "Declined — CLI command was not run.".to_string();
    }
    match run_cli(cfg, &decision["payload"], true) {
        Ok(RunCliOutcome::Executed(res)) => {
            let code = res["exit_code"].as_i64().unwrap_or(-1);
            let out = res["stdout"].as_str().unwrap_or("");
            format!("Approved and ran (exit {code}): {}", truncate(out.trim(), 300))
        }
        Ok(RunCliOutcome::Parked { summary, .. }) => summary,
        Err(e) => format!("Approved, but CLI execution failed: {e}"),
    }
}
