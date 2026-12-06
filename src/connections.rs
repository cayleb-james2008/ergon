//! The admin "Connections" library: one honest list of the apps Ergon can connect to,
//! built from `catalog/connections.json` (how each app signs in, what it can do, how
//! far it is proven) and the plugin catalog (the tools themselves).

use crate::{plugin_cloud, plugins, records};
use serde_json::{json, Value};
use std::path::Path;

const CONNECTIONS_JSON: &str = include_str!("../catalog/connections.json");

fn status_label(status: &str) -> &'static str {
    match status {
        "proven" => "Proven",
        "built" => "Built",
        _ => "Not yet proven",
    }
}

fn tool_json(a: &Value) -> Value {
    let write = a["access"].as_str() == Some("write");
    json!({
        "name": a["name"], "label": a["label"], "description": a["description"],
        "access": if write { "write" } else { "read" },
        "requires_approval": a["requires_approval"].as_bool().unwrap_or(write),
        "risk": if write { "high" } else { "low" },
    })
}

pub fn connections_json(person_data_dir: &Path, request_origin: &str) -> Value {
    let root = records::infer_root_data_dir(person_data_dir);
    let suites = plugin_cloud::list_oauth_suites_json(&root, person_data_dir, request_origin);
    let catalog = plugins::catalog_for_person(person_data_dir);
    let meta: Value = serde_json::from_str(CONNECTIONS_JSON).unwrap_or(Value::Null);
    let apps: Vec<Value> = meta["apps"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|app| {
            let mut tools: Vec<Value> = app["tools"].as_array().into_iter().flatten().map(tool_json).collect();
            for id in app["plugin_ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if let Some(p) = catalog.iter().find(|p| p.id == id) {
                    tools.extend(p.actions.iter().map(|a| tool_json(&a.to_json())));
                }
            }
            let suite = suites["suites"]
                .as_array()
                .and_then(|s| s.iter().find(|s| s["provider"] == app["provider"]))
                .cloned();
            let status = app["status"].as_str().unwrap_or("defined");
            json!({
                "id": app["id"], "name": app["name"], "blurb": app["blurb"], "auth": app["auth"],
                "status": status, "status_label": status_label(status), "proof": app["proof"],
                "risk": app["risk"], "risk_note": app["risk_note"], "admin_steps": app["admin_steps"],
                "provider": app["provider"], "can_connect": suite.is_some(),
                "sign_in": suite, "tools": tools,
            })
        })
        .collect();
    json!({ "apps": apps })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_write_tool_waits_for_approval_and_status_is_known() {
        let dir = std::env::temp_dir().join(format!("ergon-conn-{}", records::now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        let v = connections_json(&dir, "http://localhost");
        let apps = v["apps"].as_array().unwrap();
        assert!(apps.len() >= 7);
        for app in apps {
            assert!(["proven", "built", "defined"].contains(&app["status"].as_str().unwrap()));
            let tools = app["tools"].as_array().unwrap();
            assert!(!tools.is_empty(), "{} has no tools", app["id"]);
            for t in tools.iter().filter(|t| t["access"] == "write") {
                assert_eq!(t["requires_approval"], true, "{} / {}", app["id"], t["name"]);
            }
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
