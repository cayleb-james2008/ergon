//! Interactive Living Output Artifacts, Annotations & Shared Proposals (`interactive_briefs.rs`).
//!
//! Publishes CSP-hardened self-contained HTML artifacts (`default-src 'none';
//! style-src 'unsafe-inline'`) paired with clean `.md` twins under
//! `<person_data_dir>/artifacts_live/` (`0600`), stores inline click-to-comment
//! annotations in `<person_data_dir>/deliverable_annotations.json` (`0600`), and
//! manages governed shared team proposals in `<root_data_dir>/company/shared_proposals.json`
//! (`0600`).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

static ARTIFACT_LOCK: Mutex<()> = Mutex::new(());
static ARTIFACT_SEQ: AtomicU64 = AtomicU64::new(1);

pub const LIVE_ARTIFACT_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

pub fn live_artifacts_dir(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("artifacts_live")
}

pub fn annotations_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("deliverable_annotations.json")
}

pub fn shared_proposals_path(root_data_dir: &Path) -> PathBuf {
    crate::company_db::company_dir(root_data_dir).join("shared_proposals.json")
}

pub fn is_valid_artifact_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_markdown_to_safe_html_body(markdown: &str) -> String {
    let mut html = String::new();
    let mut in_list = false;
    for raw_line in markdown.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            html.push_str(&format!("<h1>{}</h1>\n", escape_html(rest.trim())));
        } else if let Some(rest) = line.strip_prefix("## ") {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            html.push_str(&format!("<h2>{}</h2>\n", escape_html(rest.trim())));
        } else if let Some(rest) = line.strip_prefix("### ") {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            html.push_str(&format!("<h3>{}</h3>\n", escape_html(rest.trim())));
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            if !in_list {
                html.push_str("<ul>\n");
                in_list = true;
            }
            html.push_str(&format!("<li>{}</li>\n", escape_html(rest.trim())));
        } else {
            if in_list {
                html.push_str("</ul>\n");
                in_list = false;
            }
            html.push_str(&format!("<p>{}</p>\n", escape_html(line)));
        }
    }
    if in_list {
        html.push_str("</ul>\n");
    }
    html
}

fn build_csp_html_document(title: &str, markdown: &str, id: &str, created_ms: u64) -> String {
    let safe_title = escape_html(title);
    let safe_id = escape_html(id);
    let body_html = render_markdown_to_safe_html_body(markdown);
    let safe_md = escape_html(markdown);
    format!(
        "<!doctype html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
         <title>{safe_title}</title>\n\
         <style>\n\
         :root{{--bg:#ffffff;--fg:#111827;--muted:#6b7280;--border:#e5e7eb;--card:#f9fafb;}}\n\
         body{{margin:0;background:var(--bg);color:var(--fg);font-family:system-ui,-apple-system,sans-serif;line-height:1.6;}}\n\
         main{{max-width:760px;margin:40px auto;padding:0 20px 64px;}}\n\
         header{{border-bottom:1px solid var(--border);padding-bottom:16px;margin-bottom:24px;display:flex;justify-content:space-between;align-items:center;gap:12px;flex-wrap:wrap;}}\n\
         .meta{{font-size:12px;color:var(--muted);}}\n\
         a.twin{{font-size:13px;color:#2563eb;text-decoration:none;border:1px solid var(--border);padding:4px 10px;border-radius:6px;}}\n\
         details{{margin-top:32px;background:var(--card);border:1px solid var(--border);border-radius:8px;padding:12px 16px;}}\n\
         summary{{cursor:pointer;font-weight:600;font-size:13px;}}\n\
         pre{{white-space:pre-wrap;word-break:break-word;font-size:12px;margin:12px 0 0;}}\n\
         </style>\n\
         </head>\n\
         <body>\n\
         <main>\n\
         <header>\n\
           <div><div class=\"meta\">Living Brief · {safe_id} · {created_ms}</div><h1>{safe_title}</h1></div>\n\
           <a class=\"twin\" href=\"/api/artifacts/live/{safe_id}.md\">View Markdown Twin</a>\n\
         </header>\n\
         <article>\n\
         {body_html}\n\
         </article>\n\
         <details>\n\
           <summary>Source Markdown</summary>\n\
           <pre>{safe_md}</pre>\n\
         </details>\n\
         </main>\n\
         </body>\n\
         </html>\n"
    )
}

fn validate_clean(field: &str, raw: &str, max_len: usize) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("{field} is required"));
    }
    if contains_secret_pattern(trimmed) || contains_host_path(trimmed) {
        return Err(format!(
            "{field} rejected: cannot contain secrets or local host paths"
        ));
    }
    Ok(crate::tools::truncate(
        &crate::contracts::scrub_user_text(trimmed),
        max_len,
    ))
}

pub fn publish_interactive_artifact(
    person_data_dir: &Path,
    author_id: &str,
    payload: &Value,
) -> Result<Value, String> {
    let title = validate_clean("title", payload["title"].as_str().unwrap_or(""), 140)?;
    let markdown = validate_clean(
        "markdown",
        payload["markdown"]
            .as_str()
            .or_else(|| payload["content"].as_str())
            .unwrap_or(""),
        32_000,
    )?;

    let now_ms = now_millis();
    let seq = ARTIFACT_SEQ.fetch_add(1, Ordering::Relaxed);
    let id = format!("brief-{now_ms}-{seq}");
    let html = build_csp_html_document(&title, &markdown, &id, now_ms);

    let dir = live_artifacts_dir(person_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create artifacts_live dir: {e}"))?;

    let meta = json!({
        "id": id,
        "title": title,
        "author_id": author_id,
        "html_url": format!("/api/artifacts/live/{id}"),
        "markdown_url": format!("/api/artifacts/live/{id}.md"),
        "created_ms": now_ms,
    });
    let meta_bytes = serde_json::to_vec_pretty(&meta)
        .map_err(|e| format!("serialize artifact metadata: {e}"))?;
    atomic_write_bytes_with_mode(&dir.join(format!("{id}.json")), &meta_bytes, Some(0o600))
        .map_err(|e| format!("write artifact meta: {e}"))?;
    atomic_write_bytes_with_mode(&dir.join(format!("{id}.html")), html.as_bytes(), Some(0o600))
        .map_err(|e| format!("write artifact html: {e}"))?;
    atomic_write_bytes_with_mode(&dir.join(format!("{id}.md")), markdown.as_bytes(), Some(0o600))
        .map_err(|e| format!("write artifact markdown: {e}"))?;

    Ok(json!({
        "ok": true,
        "id": id,
        "title": title,
        "live_url": format!("/api/artifacts/live/{id}"),
        "markdown_url": format!("/api/artifacts/live/{id}.md"),
        "created_ms": now_ms,
        "artifact": {
            "id": id,
            "title": title,
            "live_url": format!("/api/artifacts/live/{id}"),
            "html_url": format!("/api/artifacts/live/{id}"),
            "markdown_url": format!("/api/artifacts/live/{id}.md"),
            "markdown": markdown,
            "created_ms": now_ms,
        }
    }))
}

pub fn load_live_artifact(
    person_data_dir: &Path,
    id: &str,
    want_markdown: bool,
) -> Result<String, (u16, String)> {
    let clean_id = id.trim();
    if !is_valid_artifact_id(clean_id) {
        return Err((400, "invalid artifact id".to_string()));
    }
    let ext = if want_markdown { "md" } else { "html" };
    let path = live_artifacts_dir(person_data_dir).join(format!("{clean_id}.{ext}"));
    let meta = std::fs::symlink_metadata(&path)
        .map_err(|_| (404, format!("live artifact '{clean_id}' not found")))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err((400, "invalid artifact file".to_string()));
    }
    std::fs::read_to_string(&path).map_err(|e| (500, format!("read live artifact: {e}")))
}

pub fn annotate_deliverable(
    person_data_dir: &Path,
    author_name: &str,
    payload: &Value,
) -> Result<Value, String> {
    let target_id = validate_clean(
        "target_id",
        payload["target_id"]
            .as_str()
            .or_else(|| payload["path"].as_str())
            .or_else(|| payload["deliverable_id"].as_str())
            .unwrap_or(""),
        120,
    )?;
    let comment = validate_clean("comment", payload["comment"].as_str().unwrap_or(""), 500)?;
    let anchor = payload["anchor"]
        .as_str()
        .or_else(|| payload["target_label"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| validate_clean("anchor", s, 120))
        .transpose()?;

    let now_ms = now_millis();
    let seq = ARTIFACT_SEQ.fetch_add(1, Ordering::Relaxed);
    let note = json!({
        "id": format!("ann-{now_ms}-{seq}"),
        "target_id": target_id,
        "path": target_id,
        "anchor": anchor,
        "target_label": anchor,
        "comment": comment,
        "author": author_name,
        "author_name": author_name,
        "created_ms": now_ms,
        "ts_ms": now_ms,
    });

    let _guard = ARTIFACT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::fs::create_dir_all(person_data_dir)
        .map_err(|e| format!("create person dir failed: {e}"))?;
    let path = annotations_path(person_data_dir);
    let mut list: Vec<Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["annotations"].as_array().cloned())
        .unwrap_or_default();
    list.push(note.clone());
    if list.len() > 250 {
        let drop_n = list.len() - 250;
        list.drain(0..drop_n);
    }
    let bytes = serde_json::to_vec_pretty(&json!({ "version": 1, "annotations": list }))
        .map_err(|e| format!("serialize annotations: {e}"))?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600))
        .map_err(|e| format!("write annotations: {e}"))?;

    let target_notes: Vec<Value> = list
        .into_iter()
        .filter(|n| n["target_id"].as_str() == Some(&target_id))
        .collect();
    Ok(json!({
        "ok": true,
        "annotation": note,
        "annotations": target_notes,
    }))
}

pub fn list_shared_proposals(root_data_dir: &Path) -> Vec<Value> {
    let _guard = ARTIFACT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    std::fs::read_to_string(shared_proposals_path(root_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["proposals"].as_array().cloned())
        .unwrap_or_default()
}

pub fn submit_shared_proposal(
    root_data_dir: &Path,
    author: &crate::Person,
    payload: &Value,
) -> Result<Value, String> {
    let title = validate_clean("title", payload["title"].as_str().unwrap_or(""), 140)?;
    let summary = validate_clean("summary", payload["summary"].as_str().unwrap_or(""), 600)?;
    let artifact_id = payload["artifact_id"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            if is_valid_artifact_id(s) {
                Ok(s.to_string())
            } else {
                Err("invalid artifact_id".to_string())
            }
        })
        .transpose()?;

    let artifact_url = payload["artifact_url"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| validate_clean("artifact_url", s, 200))
        .transpose()?;

    let now_ms = now_millis();
    let seq = ARTIFACT_SEQ.fetch_add(1, Ordering::Relaxed);
    let proposal = json!({
        "id": format!("prop-{now_ms}-{seq}"),
        "title": title,
        "summary": summary,
        "artifact_id": artifact_id,
        "artifact_url": artifact_url,
        "status": "open",
        "author_id": author.id,
        "author_name": author.name,
        "reviewed_by_human": payload["reviewed_by_human"].as_bool().unwrap_or(true),
        "created_ms": now_ms,
    });

    let _guard = ARTIFACT_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let dir = crate::company_db::company_dir(root_data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create company dir: {e}"))?;
    let path = shared_proposals_path(root_data_dir);
    let mut list: Vec<Value> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v["proposals"].as_array().cloned())
        .unwrap_or_default();
    list.push(proposal.clone());
    if list.len() > 200 {
        let drop_n = list.len() - 200;
        list.drain(0..drop_n);
    }
    let bytes = serde_json::to_vec_pretty(&json!({ "version": 1, "proposals": list }))
        .map_err(|e| format!("serialize shared_proposals.json: {e}"))?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600))
        .map_err(|e| format!("write shared_proposals.json: {e}"))?;

    Ok(json!({
        "ok": true,
        "proposal": proposal,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_artifact_escapes_scripts_and_emits_md_twin() {
        let dir = std::env::temp_dir().join(format!("ergon-art-test-{}", now_millis()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let out = publish_interactive_artifact(
            &dir,
            "maya",
            &json!({
                "title": "Q4 Launch Brief <script>alert(1)</script>",
                "markdown": "# Launch Plan\n- Ship pricing page\n<script>bad()</script>"
            }),
        )
        .unwrap();
        let id = out["artifact"]["id"].as_str().unwrap();
        let html = load_live_artifact(&dir, id, false).unwrap();
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        let md = load_live_artifact(&dir, id, true).unwrap();
        assert!(md.contains("# Launch Plan"));
        assert!(load_live_artifact(&dir, "../etc/passwd", false).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
