#![cfg(not(target_os = "windows"))]
use std::{fs, path::PathBuf, process::Command, time::{SystemTime, UNIX_EPOCH}};

fn run(identity: Option<&str>, extra: &[&str]) -> (bool, String) {
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"))
        .join("test-data").join(format!("paired-desktop-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    if let Some(data) = identity { fs::write(root.join("node_identity.json"), data).unwrap(); }
    let output = Command::new(env!("CARGO_BIN_EXE_ergon-desktop"))
        .arg("--data").arg(&root).args(extra).output().unwrap();
    fs::remove_dir_all(root).unwrap();
    (output.status.success(), String::from_utf8_lossy(&output.stderr).to_string())
}

#[test]
fn paired_desktop_opens_hub_and_standalone_stays_local() {
    let (ok, text) = run(Some(r#"{"node_id":"node-1","hub_url":"https://hub.example"}"#), &[]);
    assert!(ok && text.contains("(https://hub.example/)"), "{text}");
    let (ok, text) = run(None, &[]);
    assert!(ok && text.contains("(http://127.0.0.1:8787/)"), "{text}");
}

#[test]
fn paired_desktop_refuses_insecure_or_invalid_hub_without_falling_back() {
    for identity in [
        r#"{"node_id":"node-1","hub_url":"http://office.example"}"#,
        r#"{"node_id":"node-1","hub_url":"https://name:password@hub.example"}"#,
        r#"{"node_id":"node-1","hub_url":"https://hub.example/path"}"#,
        r#"{"node_id":"","hub_url":"https://hub.example"}"#,
        "{broken",
    ] {
        let (ok, text) = run(Some(identity), &[]);
        assert!(!ok && !text.contains("(http://127.0.0.1:8787/)"), "{text}");
    }
}

#[test]
fn management_and_explicit_local_url_do_not_use_employee_pairing() {
    let identity = Some(r#"{"node_id":"node-1","hub_url":"https://hub.example"}"#);
    let (ok, text) = run(identity, &["--mode", "manager"]);
    assert!(ok && text.contains("(http://127.0.0.1:8787/manage)"), "{text}");
    let (ok, text) = run(identity, &["--url", "http://localhost:9000/other"]);
    assert!(ok && text.contains("(http://localhost:9000/other)"), "{text}");
}
