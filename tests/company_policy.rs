//! A rule an administrator sets for the company binds every person's agent, not only the first account's,
//! and a company set to "Local only" never sends its data to a model that lives somewhere else.

use ergon_rs::{execute_tool, llm, model_router, save_workspace_policy, Config, Person};
use serde_json::json;
use std::path::PathBuf;

fn company(tag: &str) -> (PathBuf, Config) {
    let root = std::env::temp_dir().join(format!("ergon-company-policy-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data_dir = root.join("data");
    let cfg = Config {
        workspace_dir: data_dir.join("workspace"),
        memory_path: data_dir.join("memory.md"),
        data_dir,
        model_base_url: "https://models.example.invalid/v1".to_string(),
        model_id: "any-model".to_string(),
        api_key: Some("k".to_string()),
    };
    cfg.ensure_dirs().unwrap();
    (root, cfg)
}

#[test]
fn the_air_gapped_rule_reaches_an_employees_agent() {
    let (root, cfg) = company("air-gapped");
    save_workspace_policy(&cfg.data_dir, "air_gapped").unwrap();
    let employee = cfg.person_config(&Person { id: "ruth".into(), name: "Ruth".into(), role: "office".into() });
    employee.ensure_dirs().unwrap();
    let said = execute_tool(&employee, "fetch_url", &json!({"url": "https://example.com"})).unwrap_err();
    assert!(said.contains("Air-Gapped"), "the employee's agent was not held to the company rule: {said}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn local_only_keeps_every_model_call_on_this_computer() {
    let (root, cfg) = company("local-only");
    model_router::update_routing_policy(&cfg.data_dir, &json!({"sovereignty_policy": "local_only"})).unwrap();
    let employee = cfg.person_config(&Person { id: "ruth".into(), name: "Ruth".into(), role: "office".into() });
    employee.ensure_dirs().unwrap();
    let said = llm::call_model(&employee, "s", &[json!({"role": "user", "content": "hi"})]).unwrap_err();
    assert!(said.contains("Local only"), "a remote model was called under Local only: {said}");
    // The same rule leaves a model on this computer alone: it fails only because nothing is listening here.
    let here = Config { model_base_url: "http://127.0.0.1:9/v1".into(), ..employee };
    let said = llm::call_model(&here, "s", &[json!({"role": "user", "content": "hi"})]).unwrap_err();
    assert!(!said.contains("Local only"), "a model on this computer was refused: {said}");
    let _ = std::fs::remove_dir_all(root);
}
