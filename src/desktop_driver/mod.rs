//! Cross-platform desktop automation & diagnostics driver (`sim`, `linux`, `windows`).
//!
//! Provides unified screen capture (with privacy blanking for lockscreen/password windows),
//! window & accessibility tree inspection, GUI input actions, bounded shell/elevated execution
//! with child PID tracking for <50ms emergency disconnect, and filesystem read/write helpers.

use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::tools::truncate;
use crate::tripwire;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

pub mod linux;
pub mod sim;
pub mod ui;
pub mod ui_windows;
pub mod windows;

/// Valid 4x4 slate-blue PNG for simulated/privacy-blanked screenshots.
pub const SIM_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x08, 0x02, 0x00, 0x00, 0x00, 0x26,
    0x93, 0x09, 0x29, 0x00, 0x00, 0x00, 0x16, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60,
    0xA0, 0x3D, 0x00, 0x82, 0x81, 0x81, 0xE1, 0xFF, 0x63, 0x60, 0x04, 0x00, 0x1E, 0xC6, 0x03,
    0x03, 0x68, 0xC3, 0x45, 0x59, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
    0x60, 0x82,
];

/// Valid 4x4 dark charcoal PNG emitted when privacy blanking obscures a lock/password window.
pub const PRIVACY_BLANK_PNG_BYTES: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
    0x52, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04, 0x08, 0x02, 0x00, 0x00, 0x00, 0x26,
    0x93, 0x09, 0x29, 0x00, 0x00, 0x00, 0x16, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60,
    0x60, 0x60, 0x00, 0x82, 0x81, 0x81, 0xE1, 0xFF, 0x63, 0x60, 0x04, 0x00, 0x08, 0x04, 0x01,
    0x81, 0x33, 0x89, 0x77, 0x45, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42,
    0x60, 0x82,
];

/// Tracks active child process PIDs spawned during remote sessions so emergency
/// `session.disconnect` can terminate every active child in <50ms.
#[derive(Clone, Default)]
pub struct ActiveChildTracker {
    pids: Arc<Mutex<Vec<u32>>>,
}

impl ActiveChildTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, pid: u32) {
        let mut g = self.pids.lock().unwrap_or_else(|p| p.into_inner());
        if !g.contains(&pid) {
            g.push(pid);
        }
    }

    pub fn unregister(&self, pid: u32) {
        let mut g = self.pids.lock().unwrap_or_else(|p| p.into_inner());
        g.retain(|&p| p != pid);
    }

    pub fn active_count(&self) -> usize {
        self.pids.lock().unwrap_or_else(|p| p.into_inner()).len()
    }

    /// Kill all currently tracked child processes immediately. Returns count killed.
    pub fn kill_all(&self) -> usize {
        let pids: Vec<u32> = {
            let mut g = self.pids.lock().unwrap_or_else(|p| p.into_inner());
            std::mem::take(&mut *g)
        };
        let mut killed = 0usize;
        for pid in pids {
            if kill_pid_now(pid) {
                killed += 1;
            }
        }
        killed
    }
}

#[cfg(unix)]
fn kill_pid_now(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    // SAFETY: `libc::kill` with SIGKILL terminates both the process group (`-pid`) and PID immediately.
    unsafe {
        let pg = libc::kill(-(pid as libc::pid_t), libc::SIGKILL) == 0;
        let single = libc::kill(pid as libc::pid_t, libc::SIGKILL) == 0;
        pg || single
    }
}

#[cfg(windows)]
fn kill_pid_now(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    const PROCESS_TERMINATE: u32 = 0x0001;
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut core::ffi::c_void;
        fn TerminateProcess(handle: *mut core::ffi::c_void, exit_code: u32) -> i32;
        fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    }
    // SAFETY: Win32 handle is checked for null and closed immediately after TerminateProcess.
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1) != 0;
        let _ = CloseHandle(h);
        ok
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        return Err("invalid base64 length".to_string());
    }
    let val = |c: u8| -> Result<u8, String> {
        match c {
            b'A'..=b'Z' => Ok(c - b'A'),
            b'a'..=b'z' => Ok(c - b'a' + 26),
            b'0'..=b'9' => Ok(c - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 byte '{}'", c as char)),
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for chunk in clean.chunks(4) {
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        let c = if pad2 { 0 } else { val(chunk[2])? };
        let d = if pad3 { 0 } else { val(chunk[3])? };
        let triple = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
        out.push(((triple >> 16) & 0xFF) as u8);
        if !pad2 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if !pad3 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

/// Detect whether a window title or application name belongs to a lockscreen,
/// credential prompt, or password manager so frames/a11y values are privacy-blanked.
pub fn is_sensitive_window(title: &str, app: &str) -> Option<&'static str> {
    let combined = format!("{} {}", title.trim(), app.trim()).to_ascii_lowercase();
    let patterns = [
        ("lock screen", "lockscreen_active"),
        ("lockscreen", "lockscreen_active"),
        ("gnome-screensaver", "lockscreen_active"),
        ("swaylock", "lockscreen_active"),
        ("hyprlock", "lockscreen_active"),
        ("windows security", "credential_prompt"),
        ("user account control", "uac_prompt"),
        ("polkit", "polkit_prompt"),
        ("1password", "password_manager"),
        ("bitwarden", "password_manager"),
        ("keepass", "password_manager"),
        ("lastpass", "password_manager"),
        ("dashlane", "password_manager"),
        ("passphrase", "password_prompt"),
        ("enter password", "password_prompt"),
        ("private browsing", "private_window"),
        ("incognito", "private_window"),
    ];
    for (pat, reason) in patterns {
        if combined.contains(pat) {
            return Some(reason);
        }
    }
    None
}

pub fn should_use_sim(driver_hint: Option<&str>) -> bool {
    if let Ok(env_drv) = std::env::var("ERGON_DESKTOP_DRIVER") {
        if env_drv.trim().eq_ignore_ascii_case("sim") {
            return true;
        }
    }
    driver_hint
        .map(|s| s.trim().eq_ignore_ascii_case("sim"))
        .unwrap_or(false)
}

pub fn active_driver_name(driver_hint: Option<&str>) -> &'static str {
    if should_use_sim(driver_hint) {
        return "sim";
    }
    #[cfg(target_os = "windows")]
    {
        "windows"
    }
    #[cfg(not(target_os = "windows"))]
    {
        if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            "wayland"
        } else if std::env::var_os("DISPLAY").is_some() {
            "x11"
        } else {
            "headless"
        }
    }
}

/// Sanitize command output before returning over tunnel or to LLM context.
pub fn sanitize_exec_output(raw: &str) -> String {
    let redacted = tripwire::redact(raw);
    truncate(&crate::redact_host_paths(&redacted), 16_000)
}

/// Execute a bounded shell or array-arg command with optional elevation (`sudo` on Unix)
/// and register its child PID with `tracker` for `<50ms` emergency disconnect termination.
pub fn run_bounded_exec(
    args: &Value,
    tracker: &ActiveChildTracker,
    driver_hint: Option<&str>,
) -> Result<Value, String> {
    if should_use_sim(driver_hint) {
        if let Some(sim_out) = sim::try_sim_exec(args) {
            return Ok(sim_out);
        }
    }

    let command = args["command"]
        .as_str()
        .or_else(|| args["cmd"].as_str())
        .or_else(|| args["program"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("exec.run requires 'command' or 'program'")?;
    let cmd_args: Vec<String> = args["args"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let use_shell = args["shell"].as_bool().unwrap_or(cmd_args.is_empty());
    let elevated = args["elevated"].as_bool().unwrap_or(false);
    let timeout_ms = args["timeout_ms"].as_u64().unwrap_or(15_000).clamp(100, 60_000);
    let cwd = args["cwd"].as_str().map(str::trim).filter(|s| !s.is_empty());

    let started = std::time::Instant::now();
    #[cfg(not(windows))]
    let mut proc_cmd = {
        use std::os::unix::process::CommandExt as _;
        let mut c = if elevated {
            let mut sc = std::process::Command::new("sudo");
            sc.arg("-n");
            if use_shell {
                sc.arg("sh").arg("-c").arg(command);
            } else {
                sc.arg(command).args(&cmd_args);
            }
            sc
        } else if use_shell {
            let mut sc = std::process::Command::new("sh");
            sc.arg("-c").arg(command);
            sc
        } else {
            let mut sc = std::process::Command::new(command);
            sc.args(&cmd_args);
            sc
        };
        if let Some(dir) = cwd {
            c.current_dir(dir);
        }
        c.process_group(0);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        c
    };

    #[cfg(windows)]
    let mut proc_cmd = {
        let mut c = if use_shell {
            let mut sc = std::process::Command::new("powershell.exe");
            sc.args(["-NoProfile", "-NonInteractive", "-Command", command]);
            sc
        } else {
            let mut sc = std::process::Command::new(command);
            sc.args(&cmd_args);
            sc
        };
        if let Some(dir) = cwd {
            c.current_dir(dir);
        }
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        c
    };

    let mut child = proc_cmd
        .spawn()
        .map_err(|e| format!("failed to spawn command '{command}': {e}"))?;
    let pid = child.id();
    tracker.register(pid);

    let deadline = started + std::time::Duration::from_millis(timeout_ms);
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    timed_out = true;
                    let _ = child.kill();
                    break child.wait().ok();
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(_) => break None,
        }
    };
    tracker.unregister(pid);

    let mut stdout_buf = Vec::new();
    if let Some(out) = child.stdout.take() {
        use std::io::Read as _;
        let _ = out.take(256 * 1024).read_to_end(&mut stdout_buf);
    }
    let mut stderr_buf = Vec::new();
    if let Some(err) = child.stderr.take() {
        use std::io::Read as _;
        let _ = err.take(128 * 1024).read_to_end(&mut stderr_buf);
    }

    let exit_code = status.and_then(|s| s.code()).unwrap_or(-1);
    let ok = !timed_out && status.is_some_and(|s| s.success());
    let stdout = sanitize_exec_output(&String::from_utf8_lossy(&stdout_buf));
    let stderr = sanitize_exec_output(&String::from_utf8_lossy(&stderr_buf));

    Ok(json!({
        "ok": ok,
        "exit_code": exit_code,
        "timed_out": timed_out,
        "elevated": elevated,
        "pid": pid,
        "stdout": stdout,
        "stderr": stderr,
        "duration_ms": started.elapsed().as_millis() as u64,
    }))
}

/// Hard deny-list for remote `fs.read` / `fs.write` protecting credentials, wallets, and keys.
pub fn is_sensitive_fs_path(path: &Path) -> bool {
    let s = path.to_string_lossy().to_ascii_lowercase().replace('\\', "/");
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name == ".env"
        || name.starts_with(".env.")
        || name == ".credentials.json"
        || name == "node_identity.json"
        || name == "id_rsa"
        || name == "id_ed25519"
        || s.contains(".talos-wallet")
        || s.contains(".ssh/")
        || s.contains(".gnupg/")
        || s.contains(".aws/credentials")
        || s.contains("/etc/shadow")
}

/// A file inside a shared folder: `rel` must be a plain relative path of visible names, and nothing on the way may
/// lead out of `root` (a link, say). Used when a shared space keeps a copy of a folder on this computer.
fn confined(root: &str, rel: &str) -> Result<std::path::PathBuf, String> {
    use std::path::Component;
    let base = Path::new(root).canonicalize().ok().filter(|b| b.is_dir()).ok_or_else(|| format!("no folder {root} on this computer"))?;
    let plain = !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(n) if !n.to_string_lossy().starts_with('.')));
    if !plain {
        return Err(format!("{rel} is not a file inside the shared folder"));
    }
    let full = base.join(rel);
    let mut near = full.clone();
    while !near.exists() && near.pop() {}
    if !near.canonicalize().is_ok_and(|c| c.starts_with(&base)) || std::fs::symlink_metadata(&full).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(format!("{rel} leads out of the shared folder"));
    }
    if is_sensitive_fs_path(&full) {
        return Err("forbidden: sensitive credential or key path is blocked".to_string());
    }
    Ok(full)
}

/// `args` with `path` made the full path of a file inside `root`, when a `root` is given.
fn within_root(args: &Value) -> Result<Value, String> {
    let Some(root) = args["root"].as_str().filter(|r| !r.trim().is_empty()) else { return Ok(args.clone()) };
    let mut a = args.clone();
    a["path"] = json!(confined(root, args["path"].as_str().unwrap_or(""))?.to_string_lossy());
    Ok(a)
}

/// Every file under `path` (visible ones only, no links, nothing sensitive) with its size and time, so a shared
/// space can tell what changed. Hashes come from reading a file, not from the list.
pub fn run_fs_list(args: &Value) -> Result<Value, String> {
    const MAX_LISTED: usize = 5000;
    let root = folder_here(args["path"].as_str().unwrap_or(""))?;
    if let Some(what) = too_wide(&root) {
        return Err(format!("{} is {what}, so it cannot be shared. Ask the person which folder inside it they mean; do not share something else instead", shown(&root)));
    }
    let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let (mut files, mut stack, mut complete) = (Vec::new(), vec![root.clone()], true);
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(meta) = std::fs::symlink_metadata(e.path()) else { continue };
            if e.file_name().to_string_lossy().starts_with('.') || hidden_by_system(&meta) || meta.file_type().is_symlink() || is_sensitive_fs_path(&e.path()) {
                continue;
            }
            if meta.is_dir() {
                stack.push(e.path());
            } else if files.len() >= MAX_LISTED || std::time::Instant::now() > until {
                complete = false;
            } else if let Ok(rel) = e.path().strip_prefix(&root) {
                let mtime = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                files.push(json!({"path": rel.to_string_lossy().replace('\\', "/"), "bytes": meta.len(), "mtime_ms": mtime, "read_only": meta.permissions().readonly()}));
            }
        }
    }
    Ok(json!({"ok": true, "root": shown(&root), "files": files, "complete": complete}))
}

/// A path the way a person reads it: Windows' `\\?\` long-path prefix (what `canonicalize` gives) left off.
fn shown(p: &Path) -> String {
    let s = p.to_string_lossy();
    s.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{r}")).or_else(|| s.strip_prefix(r"\\?\").map(str::to_string)).unwrap_or_else(|| s.into_owned())
}

/// A folder on this computer, `~` meaning the person's home.
fn folder_here(raw: &str) -> Result<std::path::PathBuf, String> {
    let raw = raw.trim();
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from);
    let path = match (raw.strip_prefix('~'), &home) {
        (Some(rest), Some(h)) => h.join(rest.trim_start_matches(['/', '\\'])),
        _ => Path::new(raw).to_path_buf(),
    };
    path.canonicalize().ok().filter(|p| !raw.is_empty() && p.is_dir()).ok_or_else(|| format!("there is no folder {raw} on this computer"))
}

/// The folders inside one folder (home to begin with), for choosing what to share.
pub fn run_fs_dirs(args: &Value) -> Result<Value, String> {
    let here = folder_here(args["path"].as_str().filter(|p| !p.trim().is_empty()).unwrap_or("~"))?;
    let mut dirs: Vec<String> = std::fs::read_dir(&here).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.') && !e.metadata().is_ok_and(|m| hidden_by_system(&m)) && !is_sensitive_fs_path(&e.path())).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    dirs.sort_by_key(|d| d.to_lowercase());
    Ok(json!({"ok": true, "path": shown(&here), "parent": here.parent().map(shown), "dirs": dirs, "wide": too_wide(&here)}))
}

/// Folders too wide to share: a whole drive, your user folder or anything above it, other accounts' folders, system folders.
/// Anything inside your own user folder is fine, wherever that sits.
fn too_wide(path: &Path) -> Option<&'static str> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).and_then(|h| Path::new(&h).canonicalize().ok());
    too_wide_for(path, home.as_deref())
}

fn too_wide_for(path: &Path, home: Option<&Path>) -> Option<&'static str> {
    if let Some(h) = home {
        if h.starts_with(path) {
            return Some("your whole user folder, or above it");
        }
        if path.starts_with(h) {
            return None;
        }
        // Beside the user folder, under /home or C:\Users (not directly under a drive root).
        if h.parent().is_some_and(|p| p.components().any(|c| matches!(c, std::path::Component::Normal(_)))) && h.parent() == path.parent() {
            return Some("another account's folder");
        }
    }
    let names: Vec<String> = path.components().filter_map(|c| match c { std::path::Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()), _ => None }).collect();
    match names.first().map(String::as_str) {
        None => Some("a whole drive"),
        Some("users") if matches!(names.get(1).map(String::as_str), Some("public" | "default" | "default user" | "all users")) => Some("a folder every account uses"),
        Some("windows" | "program files" | "program files (x86)" | "programdata" | "$recycle.bin" | "system volume information" | "bin" | "boot" | "dev" | "etc" | "lib" | "lib64" | "proc" | "root" | "run" | "sbin" | "sys" | "usr" | "var") => Some("a system folder"),
        _ => None,
    }
}

/// Windows hides folders such as AppData with an attribute, not a dot.
#[cfg(windows)]
fn hidden_by_system(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x6 != 0
}
#[cfg(not(windows))]
fn hidden_by_system(_: &std::fs::Metadata) -> bool {
    false
}

/// Takes a file out of a shared folder without losing it: it moves to the folder's `.ergon-removed`.
pub fn run_fs_remove(args: &Value) -> Result<Value, String> {
    let (root, rel) = (args["root"].as_str().unwrap_or(""), args["path"].as_str().unwrap_or(""));
    let full = confined(root, rel)?;
    let bytes = std::fs::read(&full).map_err(|_| format!("{rel} is not there"))?;
    if let Some(expected) = args["expected_sha256"].as_str().filter(|s| !s.is_empty()) {
        let actual = sha256_hex(&bytes);
        if actual != expected {
            return Err(format!("conflict: expected sha256 {expected}, got {actual}"));
        }
    }
    let dest = Path::new(root).canonicalize().map_err(|e| e.to_string())?.join(".ergon-removed").join(format!("{}.{}", rel.replace('/', "__"), now_millis()));
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("could not make the removed-files folder: {e}"))?;
    }
    std::fs::rename(&full, &dest).map_err(|e| format!("could not take {rel} out: {e}"))?;
    Ok(json!({"ok": true, "path": rel, "moved_to": dest.to_string_lossy()}))
}

pub fn run_fs_read(args: &Value) -> Result<Value, String> {
    let args = &within_root(args)?;
    let raw = args["path"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("fs.read requires 'path'")?;
    let path = Path::new(raw);
    if is_sensitive_fs_path(path) {
        return Err("forbidden: sensitive credential or key path is blocked".to_string());
    }
    let max_bytes = args["max_bytes"].as_u64().unwrap_or(65_536).clamp(64, 524_288) as usize;
    if args["base64"] == true && std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_FILE_BYTES as u64) {
        return Err("fs.read failed: larger than 10 MB".to_string());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("fs.read failed: {e}"))?;
    if args["base64"] == true {
        return Ok(json!({"ok": true, "path": raw, "bytes": bytes.len(), "content_base64": crate::tripwire::base64_encode(&bytes)}));
    }
    let truncated = bytes.len() > max_bytes;
    let slice = &bytes[..bytes.len().min(max_bytes)];
    let hash = sha256_hex(&bytes);
    let content = sanitize_exec_output(&String::from_utf8_lossy(slice));
    Ok(json!({
        "ok": true,
        "path": raw,
        "bytes": bytes.len(),
        "truncated": truncated,
        "sha256": hash,
        "content": content,
    }))
}

/// The largest file that travels between the workspace and the person's computer.
pub(crate) const MAX_FILE_BYTES: usize = 10 * 1024 * 1024;

/// Where a person keeps their files: their own folders and every drive but the system's.
fn file_places() -> Vec<std::path::PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from);
    let mut places: Vec<_> = home
        .iter()
        .flat_map(|h| std::fs::read_dir(h).into_iter().flatten().filter_map(Result::ok))
        .filter(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            matches!(name.as_str(), "Desktop" | "Documents" | "Downloads") || name.starts_with("OneDrive")
        })
        .map(|e| e.path())
        .collect();
    if cfg!(windows) {
        places.extend(('D'..='Z').map(|d| std::path::PathBuf::from(format!("{d}:\\"))).filter(|p| p.is_dir()));
    }
    places
}

/// Files on this computer by name, newest first. Every word of `query` has to be in the
/// path. Without a query: what is in `path`, or in the places the person keeps files.
pub fn run_fs_find(args: &Value) -> Result<Value, String> {
    const SHOWN: usize = 60;
    let words: Vec<String> = args["query"].as_str().unwrap_or("").to_lowercase().split_whitespace().map(str::to_string).collect();
    let roots = match args["path"].as_str().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if Path::new(p).is_dir() => vec![std::path::PathBuf::from(p)],
        Some(p) => return Err(format!("no folder {p} on this computer")),
        None => file_places(),
    };
    // A slow network drive must not hold the assistant up.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(12);
    let mut folders: std::collections::VecDeque<_> = roots.iter().cloned().collect();
    let (mut found, mut all_seen) = (Vec::new(), true);
    while let Some(folder) = folders.pop_front() {
        if std::time::Instant::now() > until {
            all_seen = false;
            break;
        }
        for e in std::fs::read_dir(&folder).into_iter().flatten().filter_map(Result::ok) {
            let (path, name) = (e.path(), e.file_name().to_string_lossy().to_string());
            let Ok(meta) = e.metadata() else { continue };
            if name.starts_with(['.', '$', '~']) || matches!(name.as_str(), "node_modules" | "System Volume Information") || is_sensitive_fs_path(&path) {
                continue;
            }
            if meta.is_dir() && !words.is_empty() {
                folders.push_back(path.clone());
            }
            let low = path.to_string_lossy().to_lowercase();
            if words.iter().all(|w| low.contains(w.as_str())) {
                let changed = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as u64);
                found.push((changed, path, meta.is_dir(), meta.len()));
            }
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let mut lines = vec![format!(
        "{} found in {}{}",
        found.len(),
        roots.iter().map(|r| r.display().to_string()).collect::<Vec<_>>().join(", "),
        if all_seen { "" } else { " (stopped early: give a path to look in one folder)" }
    )];
    lines.extend(found.iter().take(SHOWN).map(|(changed, path, dir, len)| {
        let (y, m, d) = crate::records::civil_from_millis(*changed);
        let what = if *dir { "folder".to_string() } else { format!("{} KB", len.div_ceil(1024)) };
        format!("{} | {what} | changed {y}-{m:02}-{d:02}", path.display())
    }));
    if found.len() > SHOWN {
        lines.push(format!("...and {} more: add a word to narrow it down", found.len() - SHOWN));
    }
    Ok(json!({"ok": true, "found": lines.join("\n")}))
}

pub fn run_fs_write(args: &Value) -> Result<Value, String> {
    let args = &within_root(args)?;
    let raw = args["path"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("fs.write requires 'path'")?;
    let path = Path::new(raw);
    if is_sensitive_fs_path(path) {
        return Err("forbidden: sensitive credential or key path is blocked".to_string());
    }
    let content = match args["content_base64"].as_str() {
        Some(b64) => crate::secret_store::base64_decode(b64)?,
        None => args["content"].as_str().ok_or("fs.write requires string 'content'")?.as_bytes().to_vec(),
    };
    if let Some(expected_sha) = args["expected_sha256"].as_str().filter(|s| !s.is_empty()) {
        if let Ok(existing) = std::fs::read(path) {
            let actual = sha256_hex(&existing);
            if actual != expected_sha {
                return Err(format!(
                    "conflict: expected sha256 {expected_sha}, got {actual}"
                ));
            }
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create parent dir: {e}"))?;
    }
    // The assistant's writes keep what they replace, so nothing is lost.
    let mut previous = None;
    if args["keep_previous"].as_bool() == Some(true) && path.is_file() {
        let kept = format!("{raw}.before-ergon-{}", now_millis());
        std::fs::copy(path, &kept).map_err(|e| format!("could not keep the old copy: {e}"))?;
        previous = Some(kept);
    }
    crate::tools::atomic_write_bytes(path, &content)
        .map_err(|e| format!("fs.write failed: {e}"))?;
    Ok(json!({
        "ok": true,
        "path": raw,
        "bytes": content.len(),
        "sha256": sha256_hex(&content),
        "previous_copy": previous,
        "ts_ms": now_millis(),
    }))
}

/// Dispatch a desktop/a11y/input action to the appropriate driver (`sim`, `windows`, or `linux`).
pub fn execute_native_or_sim(
    driver_hint: Option<&str>,
    action: &str,
    args: &Value,
    sim_state: Option<&mut sim::VirtualDesktop>,
) -> Result<Value, String> {
    // `ui.*` is background computer use: it never touches the person's mouse, keyboard or focus.
    if let Some(method) = action.strip_prefix("ui.") {
        if should_use_sim(driver_hint) {
            return sim::background(method, args);
        }
        #[cfg(target_os = "windows")]
        return ui_windows::execute(method, args);
        #[cfg(not(target_os = "windows"))]
        return Err("working in apps in the background needs a Windows computer".to_string());
    }
    if should_use_sim(driver_hint) {
        if let Some(st) = sim_state {
            return sim::execute_action(st, action, args);
        }
        let mut temp = sim::VirtualDesktop::default();
        return sim::execute_action(&mut temp, action, args);
    }

    #[cfg(target_os = "windows")]
    {
        windows::execute_action(action, args)
    }
    #[cfg(not(target_os = "windows"))]
    {
        linux::execute_action(action, args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_blanking_detects_lockscreen_and_password_managers() {
        assert_eq!(
            is_sensitive_window("1Password - Vault", "1password"),
            Some("password_manager")
        );
        assert_eq!(
            is_sensitive_window("Lock Screen", "hyprlock"),
            Some("lockscreen_active")
        );
        assert_eq!(
            is_sensitive_window("Workspace Documents", "Files"),
            None
        );
    }

    #[test]
    fn windows_paths_read_plainly_and_the_deny_list_sees_backslashes() {
        assert_eq!(shown(Path::new(r"\\?\C:\Users\Dana\Quotes")), r"C:\Users\Dana\Quotes");
        assert_eq!(shown(Path::new(r"\\?\UNC\office\share\Quotes")), r"\\office\share\Quotes");
        assert_eq!(shown(Path::new("/home/dana/Quotes")), "/home/dana/Quotes");
        assert!(is_sensitive_fs_path(Path::new(r"C:\Users\Dana\.ssh\config")) && !is_sensitive_fs_path(Path::new(r"C:\Users\Dana\Quotes\a.txt")));
    }

    #[test]
    fn a_whole_drive_the_users_folder_and_system_folders_cannot_be_shared() {
        let home = Path::new("/home/dana");
        let wide = |p: &str| too_wide_for(Path::new(p), Some(home));
        for p in ["/", "/home", "/home/dana", "/home/bob", "/usr", "/etc/ssh", "/var/log", "/Users/Public/Documents"] {
            assert!(wide(p).is_some(), "{p} should be too wide");
        }
        for p in ["/home/dana/Quotes", "/home/dana/Work/Quotes", "/data/quotes", "/srv"] {
            assert!(wide(p).is_none(), "{p} should be fine: {:?}", wide(p));
        }
        // Where the user folder itself sits under a system-looking name, what is inside it is still theirs.
        assert!(too_wide_for(Path::new("/root/Quotes"), Some(Path::new("/root"))).is_none());
        assert!(too_wide_for(Path::new("/root"), Some(Path::new("/root"))).is_some());
        let err = run_fs_list(&json!({"path": "/"})).unwrap_err();
        assert!(err.contains("cannot be shared"), "{err}");
    }

    #[test]
    fn base64_roundtrip() {
        let data = b"ergon-remote-ops-v050";
        let b64 = encode_base64(data);
        let decoded = decode_base64(&b64).unwrap();
        assert_eq!(decoded, data);
    }
}
