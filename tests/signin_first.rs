//! An ask that names an app the company set up but this person has not signed in to
//! gets its sign-in button before the agent starts.

use ergon_rs::{plugin_cloud, plugins, Config};
use serde_json::json;

#[test]
fn asks_naming_an_unsigned_app_want_its_button() {
    let root = std::env::temp_dir().join(format!("ergon-signin-first-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("workspace"),
        memory_path: root.join("data/memory.md"),
        model_base_url: "http://127.0.0.1:9".into(),
        model_id: "offline".into(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    let dir = &cfg.data_dir;

    // Nothing set up by the company: no button to show.
    assert!(plugins::signin_wanted(dir, "Install Outlook, I'll log in").is_empty());

    plugin_cloud::save_oauth_app_config(dir, &json!({"provider": "microsoft", "client_id": "app-1"})).unwrap();
    for ask in ["Hey, first install Outlook. I'll log in.", "check my OUTLOOK calendar", "Summarize my inbox", "pull my email from Microsoft 365"] {
        assert_eq!(plugins::signin_wanted(dir, ask), vec![("outlook-mail", "Outlook")], "{ask}");
    }
    // Nothing to do with their mail: no button.
    assert!(plugins::signin_wanted(dir, "Add the warehouse schedule to the database").is_empty());
    // Gmail is not set up, so naming it shows nothing.
    assert!(plugins::signin_wanted(dir, "read my gmail").is_empty());
}
