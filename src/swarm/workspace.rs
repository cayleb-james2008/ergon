//! Swarm workspace isolation (`inherit`, `share`, `branch`), cross-worktree
//! file collision detection, `git merge-tree` dry-runs, staged non-git
//! overlays, and single-writer remote-node leases.

use crate::receipts::sha256_hex;
use crate::records::now_millis;
use crate::swarm::board::{validate_safe_id, SwarmMember};
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkspaceMode {
    Inherit,
    Share,
    Branch,
}

impl WorkspaceMode {
    pub fn parse(raw: Option<&str>) -> Result<Self, String> {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            None | Some("inherit") => Ok(Self::Inherit),
            Some("share") => Ok(Self::Share),
            Some("branch") => Ok(Self::Branch),
            Some(other) => Err(format!(
                "invalid workspace mode '{other}': expected inherit, share, or branch"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Share => "share",
            Self::Branch => "branch",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ProvisionedWorkspace {
    pub mode: WorkspaceMode,
    pub path: PathBuf,
    pub branch: Option<String>,
    pub remote_lease: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceCollision {
    pub file: String,
    pub workers: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeTreeReport {
    pub clean: bool,
    pub conflicts: Vec<String>,
    pub output: String,
}

/// `git` with repository hooks and fsmonitor switched off: the workspace is
/// agent-writable, so its repo config must not get to run programs.
fn safe_git() -> Command {
    let mut cmd = Command::new("git");
    let no_hooks = if cfg!(windows) { "core.hooksPath=NUL" } else { "core.hooksPath=/dev/null" };
    cmd.args(["-c", "core.fsmonitor=false", "-c", no_hooks]);
    cmd
}

pub fn git_repo_root(dir: &Path) -> Option<PathBuf> {
    if !dir.exists() {
        return None;
    }
    let out = safe_git()
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let root = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if root.is_empty() {
        return None;
    }
    // Also require at least one commit (HEAD) for worktree/clone isolation.
    let head = safe_git()
        .arg("-C")
        .arg(&root)
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .ok()?;
    if !head.status.success() {
        return None;
    }
    Some(PathBuf::from(root))
}

fn leases_dir(swarm_dir: &Path) -> PathBuf {
    swarm_dir.join("leases")
}

pub fn acquire_remote_lease(
    swarm_dir: &Path,
    node_id: &str,
    worker: &str,
) -> Result<PathBuf, String> {
    let clean_node = validate_safe_id(node_id, "remote_node_id")?;
    let dir = leases_dir(swarm_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create leases dir: {e}"))?;
    let lease_path = dir.join(format!("{clean_node}.lease"));
    let payload = json!({
        "node_id": clean_node,
        "holder": worker,
        "acquired_ms": now_millis(),
    });
    let mut f = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lease_path)
    {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let holder = std::fs::read_to_string(&lease_path)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| v["holder"].as_str().map(str::to_string))
                .unwrap_or_else(|| "another worker".to_string());
            return Err(format!(
                "remote node '{clean_node}' already leased by '{holder}' (single-writer share lease)"
            ));
        }
        Err(e) => return Err(format!("acquire remote lease: {e}")),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&lease_path, std::fs::Permissions::from_mode(0o600));
    }
    let _ = f.write_all(payload.to_string().as_bytes());
    Ok(lease_path)
}

pub fn release_remote_lease_for_worker(swarm_dir: &Path, worker: &str) {
    let dir = leases_dir(swarm_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        let holder = std::fs::read_to_string(&p)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v["holder"].as_str().map(str::to_string));
        if holder.as_deref() == Some(worker) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

fn manifest_path(swarm_dir: &Path, worker: &str) -> PathBuf {
    swarm_dir
        .join("workspaces")
        .join(format!("{worker}.manifest.json"))
}

fn copy_workspace_tree_and_manifest(
    src_root: &Path,
    dest_root: &Path,
    manifest_out: &Path,
) -> Result<(), String> {
    std::fs::create_dir_all(dest_root)
        .map_err(|e| format!("create overlay dir {}: {e}", dest_root.display()))?;
    let mut hashes: BTreeMap<String, String> = BTreeMap::new();
    if src_root.exists() {
        copy_dir_recursive(src_root, src_root, dest_root, &mut hashes)?;
    }
    let body = serde_json::to_vec_pretty(&json!({ "files": hashes }))
        .map_err(|e| format!("serialize overlay manifest: {e}"))?;
    atomic_write_bytes_with_mode(manifest_out, &body, Some(0o600))
        .map_err(|e| format!("write overlay manifest: {e}"))?;
    Ok(())
}

fn copy_dir_recursive(
    root: &Path,
    cur_src: &Path,
    cur_dest: &Path,
    hashes: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(cur_src)
        .map_err(|e| format!("read dir {}: {e}", cur_src.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), ".git" | "target" | "node_modules") {
            continue;
        }
        let src_p = entry.path();
        let Ok(md) = src_p.symlink_metadata() else {
            continue;
        };
        if md.file_type().is_symlink() {
            continue;
        }
        let dest_p = cur_dest.join(&name);
        if md.is_dir() {
            std::fs::create_dir_all(&dest_p)
                .map_err(|e| format!("create subdir {}: {e}", dest_p.display()))?;
            copy_dir_recursive(root, &src_p, &dest_p, hashes)?;
        } else if md.is_file() {
            let bytes = std::fs::read(&src_p)
                .map_err(|e| format!("read {}: {e}", src_p.display()))?;
            let rel = src_p
                .strip_prefix(root)
                .unwrap_or(&src_p)
                .to_string_lossy()
                .replace('\\', "/");
            hashes.insert(rel, sha256_hex(&bytes));
            std::fs::write(&dest_p, &bytes)
                .map_err(|e| format!("copy {}: {e}", dest_p.display()))?;
        }
    }
    Ok(())
}

fn collect_current_hashes(
    root: &Path,
    cur: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), String> {
    let entries = std::fs::read_dir(cur).map_err(|e| format!("read {}: {e}", cur.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if matches!(name_str.as_ref(), ".git" | "target" | "node_modules") {
            continue;
        }
        let p = entry.path();
        let Ok(md) = p.symlink_metadata() else {
            continue;
        };
        if md.file_type().is_symlink() {
            continue;
        }
        if md.is_dir() {
            collect_current_hashes(root, &p, out)?;
        } else if md.is_file() {
            let bytes = std::fs::read(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
            let rel = p
                .strip_prefix(root)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, sha256_hex(&bytes));
        }
    }
    Ok(())
}

pub fn provision_workspace(
    base_workspace: &Path,
    swarm_dir: &Path,
    swarm_id: &str,
    worker: &str,
    mode: WorkspaceMode,
    remote_node_id: Option<&str>,
) -> Result<ProvisionedWorkspace, String> {
    match mode {
        WorkspaceMode::Inherit => {
            std::fs::create_dir_all(base_workspace)
                .map_err(|e| format!("ensure inherit workspace: {e}"))?;
            Ok(ProvisionedWorkspace {
                mode,
                path: base_workspace.to_path_buf(),
                branch: None,
                remote_lease: None,
            })
        }
        WorkspaceMode::Share => {
            if let Some(node_id) = remote_node_id.map(str::trim).filter(|s| !s.is_empty()) {
                acquire_remote_lease(swarm_dir, node_id, worker)?;
                let ws_dir = swarm_dir.join("workspaces").join(worker);
                std::fs::create_dir_all(&ws_dir)
                    .map_err(|e| format!("create remote lease workspace: {e}"))?;
                return Ok(ProvisionedWorkspace {
                    mode,
                    path: ws_dir,
                    branch: None,
                    remote_lease: Some(node_id.to_string()),
                });
            }
            if let Some(repo_root) = git_repo_root(base_workspace) {
                let wt_dir = swarm_dir.join("workspaces").join(worker);
                if let Some(parent) = wt_dir.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create worktrees parent: {e}"))?;
                }
                let branch = format!(
                    "swarm-{}-{}",
                    swarm_id.chars().take(24).collect::<String>(),
                    worker
                );
                let _ = safe_git()
                    .arg("-C")
                    .arg(&repo_root)
                    .args(["worktree", "remove", "--force"])
                    .arg(&wt_dir)
                    .output();
                let _ = safe_git()
                    .arg("-C")
                    .arg(&repo_root)
                    .args(["branch", "-D", &branch])
                    .output();
                let out = safe_git()
                    .arg("-C")
                    .arg(&repo_root)
                    .args(["worktree", "add", "-b", &branch])
                    .arg(&wt_dir)
                    .arg("HEAD")
                    .output()
                    .map_err(|e| format!("spawn git worktree: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "git worktree add failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                Ok(ProvisionedWorkspace {
                    mode,
                    path: wt_dir,
                    branch: Some(branch),
                    remote_lease: None,
                })
            } else {
                let overlay_dir = swarm_dir.join("workspaces").join(worker);
                if overlay_dir.exists() {
                    let _ = std::fs::remove_dir_all(&overlay_dir);
                }
                copy_workspace_tree_and_manifest(
                    base_workspace,
                    &overlay_dir,
                    &manifest_path(swarm_dir, worker),
                )?;
                Ok(ProvisionedWorkspace {
                    mode,
                    path: overlay_dir,
                    branch: None,
                    remote_lease: None,
                })
            }
        }
        WorkspaceMode::Branch => {
            if let Some(repo_root) = git_repo_root(base_workspace) {
                let clone_dir = swarm_dir.join("clones").join(worker);
                if let Some(parent) = clone_dir.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("create clones parent: {e}"))?;
                }
                if clone_dir.exists() {
                    let _ = std::fs::remove_dir_all(&clone_dir);
                }
                let out = safe_git()
                    .arg("clone")
                    .arg("--no-hardlinks")
                    .arg(&repo_root)
                    .arg(&clone_dir)
                    .output()
                    .map_err(|e| format!("spawn git clone: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "git clone failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                let branch = format!(
                    "swarm-{}-{}",
                    swarm_id.chars().take(24).collect::<String>(),
                    worker
                );
                let _ = safe_git()
                    .arg("-C")
                    .arg(&clone_dir)
                    .args(["checkout", "-b", &branch])
                    .output();
                Ok(ProvisionedWorkspace {
                    mode,
                    path: clone_dir,
                    branch: Some(branch),
                    remote_lease: None,
                })
            } else {
                let clone_dir = swarm_dir.join("clones").join(worker);
                if clone_dir.exists() {
                    let _ = std::fs::remove_dir_all(&clone_dir);
                }
                copy_workspace_tree_and_manifest(
                    base_workspace,
                    &clone_dir,
                    &manifest_path(swarm_dir, worker),
                )?;
                Ok(ProvisionedWorkspace {
                    mode,
                    path: clone_dir,
                    branch: None,
                    remote_lease: None,
                })
            }
        }
    }
}

pub fn cleanup_workspace(
    swarm_dir: &Path,
    base_workspace: &Path,
    worker: &str,
    mode: WorkspaceMode,
    workspace_path: &Path,
) {
    release_remote_lease_for_worker(swarm_dir, worker);
    if mode == WorkspaceMode::Inherit {
        return;
    }
    let canon_swarm = swarm_dir
        .canonicalize()
        .unwrap_or_else(|_| swarm_dir.to_path_buf());
    let canon_ws = workspace_path
        .canonicalize()
        .unwrap_or_else(|_| workspace_path.to_path_buf());
    // Never delete anything outside this swarm's own directory.
    if !canon_ws.starts_with(&canon_swarm) {
        return;
    }

    if let Some(repo_root) = git_repo_root(base_workspace) {
        let branch_out = safe_git()
            .arg("-C")
            .arg(workspace_path)
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
            .ok();
        let branch_name = branch_out
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|b| b.starts_with("swarm-"));

        if mode == WorkspaceMode::Share {
            let _ = safe_git()
                .arg("-C")
                .arg(&repo_root)
                .args(["worktree", "remove", "--force"])
                .arg(workspace_path)
                .output();
        }
        if let Some(br) = branch_name {
            let _ = safe_git()
                .arg("-C")
                .arg(&repo_root)
                .args(["branch", "-D", &br])
                .output();
        }
    }

    if workspace_path.exists() {
        let _ = std::fs::remove_dir_all(workspace_path);
    }
    let m_path = manifest_path(swarm_dir, worker);
    if m_path.exists() {
        let _ = std::fs::remove_file(m_path);
    }
}

fn modified_files_in_worker_workspace(
    swarm_dir: &Path,
    worker: &str,
    ws_path: &Path,
) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    if !ws_path.exists() {
        return files;
    }
    if ws_path.join(".git").exists() {
        if let Ok(out) = safe_git()
            .arg("-C")
            .arg(ws_path)
            .args(["status", "--porcelain"])
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if line.len() > 3 {
                        let path = line[3..].trim().trim_matches('"');
                        if !path.is_empty() {
                            files.insert(path.replace('\\', "/"));
                        }
                    }
                }
            }
        }
        if let Ok(out) = safe_git()
            .arg("-C")
            .arg(ws_path)
            .args(["diff", "--name-only", "HEAD@{1}..HEAD"])
            .output()
        {
            if out.status.success() {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    let p = line.trim();
                    if !p.is_empty() {
                        files.insert(p.replace('\\', "/"));
                    }
                }
            }
        }
        return files;
    }

    // Non-git overlay: diff current hashes against baseline manifest.
    let mut baseline: BTreeMap<String, String> = BTreeMap::new();
    if let Ok(text) = std::fs::read_to_string(manifest_path(swarm_dir, worker)) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(obj) = v["files"].as_object() {
                for (k, val) in obj {
                    if let Some(h) = val.as_str() {
                        baseline.insert(k.clone(), h.to_string());
                    }
                }
            }
        }
    }
    let mut current = BTreeMap::new();
    let _ = collect_current_hashes(ws_path, ws_path, &mut current);
    for (k, v) in &current {
        if baseline.get(k) != Some(v) {
            files.insert(k.clone());
        }
    }
    for k in baseline.keys() {
        if !current.contains_key(k) {
            files.insert(k.clone());
        }
    }
    files
}

/// Detect files modified concurrently across multiple active `share` / `branch` workspaces.
pub fn check_cross_worktree_collisions(
    swarm_dir: &Path,
    members: &BTreeMap<String, SwarmMember>,
) -> Vec<WorkspaceCollision> {
    let mut by_file: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, m) in members {
        if m.state == "killed" || m.workspace_mode == "inherit" {
            continue;
        }
        let ws = Path::new(&m.workspace_path);
        for f in modified_files_in_worker_workspace(swarm_dir, name, ws) {
            by_file.entry(f).or_default().push(name.clone());
        }
    }
    by_file
        .into_iter()
        .filter(|(_, workers)| workers.len() > 1)
        .map(|(file, workers)| WorkspaceCollision { file, workers })
        .collect()
}

/// Run a non-mutating `git merge-tree` dry run between `base_ref` and `branch_ref` inside `repo_dir`.
pub fn git_merge_tree_dry_run(
    repo_dir: &Path,
    base_ref: &str,
    branch_ref: &str,
) -> Result<MergeTreeReport, String> {
    let modern = safe_git()
        .arg("-C")
        .arg(repo_dir)
        .args(["merge-tree", "--write-tree", base_ref, branch_ref])
        .output()
        .map_err(|e| format!("spawn git merge-tree: {e}"))?;
    let stdout = String::from_utf8_lossy(&modern.stdout).to_string();
    let stderr = String::from_utf8_lossy(&modern.stderr).to_string();
    if modern.status.success() {
        return Ok(MergeTreeReport {
            clean: true,
            conflicts: Vec::new(),
            output: stdout.trim().to_string(),
        });
    }
    if stderr.contains("unknown option") || stderr.contains("usage:") {
        let mb = safe_git()
            .arg("-C")
            .arg(repo_dir)
            .args(["merge-base", base_ref, branch_ref])
            .output()
            .map_err(|e| format!("git merge-base: {e}"))?;
        let base_oid = String::from_utf8_lossy(&mb.stdout).trim().to_string();
        let legacy = safe_git()
            .arg("-C")
            .arg(repo_dir)
            .args(["merge-tree", &base_oid, base_ref, branch_ref])
            .output()
            .map_err(|e| format!("git merge-tree legacy: {e}"))?;
        let leg_out = String::from_utf8_lossy(&legacy.stdout).to_string();
        let conflicts: Vec<String> = leg_out
            .lines()
            .filter(|l| l.contains("changed in both") || l.contains("CONFLICT"))
            .map(str::to_string)
            .collect();
        return Ok(MergeTreeReport {
            clean: conflicts.is_empty(),
            conflicts,
            output: leg_out,
        });
    }
    let conflicts: Vec<String> = stdout
        .lines()
        .filter(|l| l.contains("CONFLICT"))
        .map(str::to_string)
        .collect();
    Ok(MergeTreeReport {
        clean: false,
        conflicts,
        output: format!("{stdout}\n{stderr}").trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swarm_git_never_runs_repo_hooks_or_fsmonitor() {
        let cmd = safe_git();
        let args: Vec<String> = cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(args.iter().any(|a| a == "core.fsmonitor=false"), "{args:?}");
        assert!(args.iter().any(|a| a.starts_with("core.hooksPath=")), "{args:?}");
    }
}
