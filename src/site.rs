//! Website edits an agent made go live only after a person says yes. The site is a git folder named
//! `website` in the person's workspace. The agent edits files there; `publish_website` lists what
//! changed on one card. A yes commits and pushes it, then runs the company's deploy connector (for
//! example the Coolify one) so the server picks it up. A no changes nothing online.

use crate::{connectors, records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

pub const KIND: &str = "site_publish";

fn site_dir(cfg: &Config) -> Result<PathBuf, String> {
    let dir = cfg.workspace_dir.join("website");
    let real = dir.symlink_metadata().map_err(|_| "there is no website folder in your files yet".to_string())?;
    if real.file_type().is_symlink() || !dir.join(".git").exists() {
        return Err("the website folder is not a git folder".to_string());
    }
    Ok(dir)
}

fn git(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Ergon", "-c", "user.email=ergon@localhost"])
        .args(args)
        .output()
        .map_err(|e| format!("git is not available: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The agent asks to publish: one card listing the changed pages. Nothing is pushed here.
pub fn request(cfg: &Config, deploy_connector: Option<&str>, thread_id: &str) -> Result<String, String> {
    let dir = site_dir(cfg)?;
    let changed: Vec<String> = git(&dir, &["status", "--porcelain"])?.lines().map(|l| l[3.min(l.len())..].trim().to_string()).filter(|l| !l.is_empty()).collect();
    if changed.is_empty() {
        return Err("nothing on the website has changed, so there is nothing to publish".to_string());
    }
    let steps: Vec<Value> = changed.iter().take(12).enumerate().map(|(i, f)| json!({"id": format!("f{i}"), "text": format!("Changed: {f}"), "later": false})).collect();
    let id = records::add_decision_with(
        &cfg.data_dir,
        KIND,
        &format!("Put {} changed page{} on the live website?", changed.len(), if changed.len() == 1 { "" } else { "s" }),
        None,
        thread_id,
        json!({"title": "Publish the website?", "yes": "Publish it", "no": "Not now", "steps": steps, "deploy_connector": deploy_connector, "files": changed}),
    );
    let page = changed.iter().find(|f| f.ends_with(".html")).map(|f| f.trim_matches('"').trim_start_matches("website/").to_string()).unwrap_or_else(|| "index.html".to_string());
    Ok(format!("waiting for your person's yes (decision {id}); nothing is live yet. Preview link for your summary card: /api/site/preview/{page}"))
}

/// The yes or no on a publish card. `None` for any other decision.
pub fn settle(cfg: &Config, decision: &Value, approve: bool) -> Option<String> {
    if decision["kind"].as_str()? != KIND {
        return None;
    }
    if !approve {
        return Some("You said no. The website was not changed.".to_string());
    }
    let dir = match site_dir(cfg) {
        Ok(d) => d,
        Err(e) => return Some(format!("Approved, but nothing was published: {e}")),
    };
    let sent = git(&dir, &["add", "-A"]).and_then(|_| git(&dir, &["commit", "-m", "Website update approved in Ergon"])).and_then(|_| git(&dir, &["push", "origin", "HEAD"]));
    if let Err(e) = sent {
        return Some(format!("Approved, but the changes could not be sent to the site's repository: {e}"));
    }
    Some(match decision["deploy_connector"].as_str().filter(|c| !c.is_empty()) {
        None => "Published. The changes are in the site's repository.".to_string(),
        Some(c) => format!("Published. {}", connectors::settle_delivery_decision(cfg, &json!({"connector_id": c, "payload": {}}))),
    })
}
