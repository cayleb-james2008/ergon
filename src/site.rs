//! Website edits an agent made go live only after a person says yes. The site is a git folder named
//! `website` in the person's workspace. The agent edits files there; `publish_website` lists what
//! changed on one card. A yes commits and pushes it, then runs the company's deploy connector (for
//! example the Coolify one) so the server picks it up. A no changes nothing online.

use crate::{connectors, records, Config};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

const VERCEL_API: &str = "https://api.vercel.com";
const MAX_SITE_BYTES: u64 = 200 * 1024 * 1024;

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
    let has_remote = git(&dir, &["remote"]).is_ok_and(|r| !r.trim().is_empty());
    let sent = git(&dir, &["add", "-A"]).and_then(|_| git(&dir, &["commit", "-m", "Website update approved in Ergon"])).and_then(|_| if has_remote { git(&dir, &["push", "origin", "HEAD"]) } else { Ok(String::new()) });
    if let Err(e) = sent {
        return Some(format!("Approved, but the changes could not be saved: {e}"));
    }
    if let Some(conf) = vercel_config(cfg) {
        return Some(match deploy_vercel(&dir, &conf) {
            Ok(url) if conf.production => format!("Published. The live site is updating: {url}"),
            Ok(url) => format!("Published as a preview, the live site is untouched: {url}"),
            Err(e) => format!("Approved and saved, but Vercel did not take it: {e}"),
        });
    }
    Some(match decision["deploy_connector"].as_str().filter(|c| !c.is_empty()) {
        None => "Published. The changes are in the site's repository.".to_string(),
        Some(c) => format!("Published. {}", connectors::settle_delivery_decision(cfg, &json!({"connector_id": c, "payload": {}}))),
    })
}

/// Where the site lives on Vercel. Set in `company/site.json`; the token is the vault secret `vercel_token`.
/// Edits go out as a preview unless `production` is true, so the live site only changes when a company chooses so.
pub struct Vercel {
    pub project: String,
    pub team: String,
    pub production: bool,
    pub api: String,
    token: String,
}

pub fn vercel_config(cfg: &Config) -> Option<Vercel> {
    let v: Value = serde_json::from_slice(&std::fs::read(cfg.data_dir.join("company/site.json")).ok()?).ok()?;
    let project = v["vercel_project"].as_str().filter(|p| !p.is_empty())?.to_string();
    let token = crate::secret_store::get_secret(&cfg.data_dir, "vercel_token").ok().flatten().filter(|t| !t.is_empty())?;
    Some(Vercel {
        project,
        team: v["vercel_team"].as_str().unwrap_or("").to_string(),
        production: v["production"] == true,
        api: v["api"].as_str().unwrap_or(VERCEL_API).trim_end_matches('/').to_string(),
        token,
    })
}

fn site_files(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let t = e.file_type().map_err(|e| e.to_string())?;
        if t.is_symlink() || name == ".git" || name == "node_modules" {
            continue;
        }
        if t.is_dir() {
            site_files(&p, base, out)?;
        } else {
            out.push((p.strip_prefix(base).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/"), p));
        }
    }
    Ok(())
}

fn sha1_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Uploads every file, then asks Vercel for a deployment of exactly that folder. Returns the deployment's address.
pub fn deploy_vercel(dir: &std::path::Path, v: &Vercel) -> Result<String, String> {
    let mut files = Vec::new();
    site_files(dir, dir, &mut files)?;
    let mut total = 0u64;
    let mut listed = Vec::new();
    let team = if v.team.is_empty() { String::new() } else { format!("teamId={}", v.team) };
    for (name, path) in &files {
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        total += bytes.len() as u64;
        if total > MAX_SITE_BYTES {
            return Err("the site is larger than 200 MB".to_string());
        }
        let sha = sha1_hex(&bytes);
        ureq::post(&format!("{}/v2/files?{team}", v.api))
            .set("Authorization", &format!("Bearer {}", v.token))
            .set("x-vercel-digest", &sha)
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&bytes)
            .map_err(|e| format!("could not upload {name}: {e}"))?;
        listed.push(json!({"file": name, "sha": sha, "size": bytes.len()}));
    }
    let mut body = json!({"name": v.project, "project": v.project, "files": listed, "projectSettings": {"framework": null}});
    if v.production {
        body["target"] = json!("production");
    }
    let r: Value = ureq::post(&format!("{}/v13/deployments?skipAutoDetectionConfirmation=1&{team}", v.api))
        .set("Authorization", &format!("Bearer {}", v.token))
        .send_json(body)
        .map_err(|e| format!("could not create the deployment: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    r["url"].as_str().map(|u| format!("https://{u}")).ok_or_else(|| "Vercel did not say where the deployment is".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    /// A stand-in Vercel that records each request line and body size, and answers like the real one.
    fn stub() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(h) = text.find("\r\n\r\n") {
                        let len = text[..h].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if buf.len() >= h + 4 + len {
                            log.lock().unwrap().push(text);
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let body = r#"{"url":"bakery-concept-abc.vercel.app"}"#;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (addr, seen)
    }

    #[test]
    fn a_site_goes_to_vercel_as_a_preview_unless_the_company_says_production() {
        let dir = std::env::temp_dir().join(format!("ergon-site-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<h1>Hi</h1>").unwrap();
        std::fs::write(dir.join("assets/a.txt"), "a").unwrap();
        let (api, seen) = stub();
        let mut v = Vercel { project: "bakery-concept".into(), team: "team_x".into(), production: false, api, token: "t".into() };
        let url = deploy_vercel(&dir, &v).unwrap();
        assert_eq!(url, "https://bakery-concept-abc.vercel.app");
        let log = seen.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|r| r.starts_with("POST /v2/files?teamId=team_x")).count(), 2);
        let dep = log.iter().find(|r| r.starts_with("POST /v13/deployments")).unwrap();
        assert!(dep.contains("\"index.html\"") && dep.contains("\"assets/a.txt\"") && !dep.contains("production"));
        v.production = true;
        deploy_vercel(&dir, &v).unwrap();
        assert!(seen.lock().unwrap().iter().filter(|r| r.starts_with("POST /v13/deployments")).last().unwrap().contains("production"));
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    /// Real Vercel, preview only. Run by hand: ERGON_VERCEL_TOKEN_FILE=<file holding the token> ERGON_VERCEL_PROJECT=bakery-concept
    /// ERGON_VERCEL_TEAM=<team id> ERGON_SITE_DIR=<folder> cargo test --lib real_vercel_preview -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_vercel_preview() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let token = std::fs::read_to_string(env("ERGON_VERCEL_TOKEN_FILE")).unwrap().trim().to_string();
        let v = Vercel { project: env("ERGON_VERCEL_PROJECT"), team: env("ERGON_VERCEL_TEAM"), production: false, api: VERCEL_API.into(), token };
        let url = deploy_vercel(std::path::Path::new(&env("ERGON_SITE_DIR")), &v).unwrap();
        println!("PREVIEW {url}");
    }
}
