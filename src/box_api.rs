//! Lets an administrator's agent run the company box: Coolify (apps, databases, settings, domains,
//! deploys, backups) and the private network (Headscale: devices, access rules). Looking is free;
//! every change waits on one card with the exact call, and runs only after the administrator's yes.
//! The tokens come from the box installer and are never shown to the agent.

use crate::records;
use crate::Config;
use serde_json::{json, Value};

pub const KIND: &str = "box_change";

fn target(service: &str) -> Result<(String, String), String> {
    let (u, k) = match service {
        "coolify" => ("ERGON_COOLIFY_URL", "ERGON_COOLIFY_TOKEN"),
        "network" => ("ERGON_HEADSCALE_URL", "ERGON_HEADSCALE_KEY"),
        other => return Err(format!("service must be coolify or network, not '{other}'")),
    };
    let get = |k: &str| std::env::var(k).ok().map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| !v.is_empty());
    match (get(u), get(k)) {
        (Some(u), Some(k)) => Ok((u, k)),
        _ => Err(format!("{service} is not connected on this box ({u} and {k} are not set)")),
    }
}

/// Checks the call before anything is asked or sent.
fn checked(args: &Value) -> Result<(String, String, String, Option<Value>), String> {
    let service = args["service"].as_str().unwrap_or("").trim().to_string();
    let method = args["method"].as_str().unwrap_or("GET").trim().to_ascii_uppercase();
    let path = args["path"].as_str().unwrap_or("").trim().to_string();
    target(&service)?;
    if !matches!(method.as_str(), "GET" | "POST" | "PATCH" | "PUT" | "DELETE") {
        return Err(format!("method must be GET, POST, PATCH, PUT or DELETE, not '{method}'"));
    }
    if !path.starts_with("/api/v1/") || path.contains("..") || path.contains("://") || path.chars().any(char::is_whitespace) {
        return Err("path must be an API path starting with /api/v1/".to_string());
    }
    let body = args.get("body").filter(|b| !b.is_null()).cloned();
    Ok((service, method, path, body))
}

fn send(service: &str, method: &str, path: &str, body: Option<&Value>) -> Result<String, String> {
    let (base, key) = target(service)?;
    let out = crate::tailnet::call(&base, &key, method, path, body)?;
    Ok(crate::truncate(&serde_json::to_string(&out).unwrap_or_default(), 8000))
}

/// The agent's call. Reads answer at once; changes become one card for the administrator.
pub fn request(cfg: &Config, is_admin: bool, args: &Value, thread_id: &str) -> Result<String, String> {
    if !is_admin {
        return Err("only an administrator's assistant can manage the company box".to_string());
    }
    let (service, method, path, body) = checked(args)?;
    if method == "GET" {
        return send(&service, &method, &path, None);
    }
    let why = args["why"].as_str().map(str::trim).filter(|w| !w.is_empty()).ok_or("say in plain words what this change does and why (why)")?;
    let name = if service == "coolify" { "Coolify" } else { "the company network" };
    let mut steps = vec![json!({"id": "call", "text": format!("{method} {path} on {name}"), "later": false})];
    if let Some(b) = &body {
        steps.push(json!({"id": "body", "text": format!("With: {}", crate::truncate(&b.to_string(), 600)), "later": false}));
    }
    let id = records::add_decision_with(
        &cfg.data_dir,
        KIND,
        crate::truncate(why, 200).as_str(),
        None,
        thread_id,
        json!({"title": format!("Change {name}?"), "yes": "Make the change", "no": "Not now", "steps": steps, "service": service, "method": method, "api_path": path, "body": body}),
    );
    Ok(format!("waiting for your person's yes (card {id}); nothing on the box has changed yet"))
}

/// The yes or no on a box card. `None` for any other decision.
pub fn settle(decision: &Value, approve: bool) -> Option<String> {
    if decision["kind"].as_str()? != KIND {
        return None;
    }
    if !approve {
        return Some("You said no. Nothing on the box was changed.".to_string());
    }
    // Re-check what was stored (as `api_path`: the record keeps its own `path`), so a card only ever runs the call it showed.
    let call = json!({"service": decision["service"], "method": decision["method"], "path": decision["api_path"], "body": decision["body"]});
    Some(match checked(&call).and_then(|(s, m, p, b)| send(&s, &m, &p, b.as_ref())) {
        Ok(out) => format!("Done. The box answered: {out}"),
        Err(e) => format!("Approved, but the change did not go through: {e}"),
    })
}
