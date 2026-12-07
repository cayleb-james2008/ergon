//! A company's customizations travel as one file: export from one box, preview and apply on another.
use ergon_rs::preset;
use serde_json::json;

fn box_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ergon-preset-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("company/desk")).unwrap();
    d
}

#[test]
fn preset_moves_a_company_between_boxes_and_refuses_secrets_and_strangers() {
    let (a, b) = (box_dir("a"), box_dir("b"));
    std::fs::write(a.join("library.json"), r#"{"items":[{"id":"quote","kind":"tool"}]}"#).unwrap();
    std::fs::write(a.join("company/desk/price_book.json"), r#"{"chair":4500}"#).unwrap();
    std::fs::write(a.join("auth_users.json"), r#"{"users":["never"]}"#).unwrap();
    std::fs::write(a.join("company/signal_rules.json"), r#"{"api_key":"sk-leak"}"#).unwrap();

    let p = preset::export(&a, "acme", 1);
    let files = p["files"].as_object().unwrap();
    assert_eq!(files.len(), 2, "only portable, secret-free files: {files:?}");
    assert!(!p.to_string().contains("sk-leak") && !p.to_string().contains("never"));

    assert!(preset::preview(&b, &p).unwrap().iter().all(|(_, s)| *s == "new"));
    assert!(!b.join("library.json").exists(), "preview must not write");
    preset::apply(&b, &p).unwrap();
    assert_eq!(std::fs::read_to_string(b.join("company/desk/price_book.json")).unwrap().contains("4500"), true);

    // Second apply over a changed file keeps the old copy; identical files are left alone.
    std::fs::write(b.join("library.json"), r#"{"items":[]}"#).unwrap();
    let plan = preset::apply(&b, &p).unwrap();
    assert!(plan.contains(&("library.json".into(), "changed")) && plan.contains(&("company/desk/price_book.json".into(), "same")));
    assert!(b.join("library.json.before-preset").exists());

    let evil = json!({"ergon_preset": 1, "files": {"auth_users.json": {}}});
    assert!(preset::apply(&b, &evil).unwrap_err().contains("may not carry"));
    let leaky = json!({"ergon_preset": 1, "files": {"library.json": {"password": "x"}}});
    assert!(preset::preview(&b, &leaky).is_err());
    assert!(preset::preview(&b, &json!({"files": {}})).is_err());
}
