//! A company's customizations travel as one file: export from one box, preview and apply on another.
use ergon_rs::preset;
use serde_json::json;

fn box_dir(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("ergon-preset-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("company/desk/estimating")).unwrap();
    d
}

#[test]
fn preset_moves_a_company_between_boxes_and_refuses_secrets_and_strangers() {
    let (a, b) = (box_dir("a"), box_dir("b"));
    std::fs::write(a.join("library.json"), r#"{"items":[{"id":"quote","kind":"tool"}]}"#).unwrap();
    std::fs::write(a.join("company/desk/estimating/price_book.json"), r#"{"chair":4500}"#).unwrap();
    std::fs::write(a.join("auth_users.json"), r#"{"users":["never"]}"#).unwrap();
    std::fs::write(a.join("company/signal_rules.json"), r#"{"api_key":"sk-leak"}"#).unwrap();

    let p = preset::export(&a, "acme", 1);
    let files = p["files"].as_object().unwrap();
    assert_eq!(files.len(), 2, "only portable, secret-free files: {files:?}");
    assert!(!p.to_string().contains("sk-leak") && !p.to_string().contains("never"));

    assert!(preset::preview(&b, &p).unwrap().iter().all(|(_, s)| *s == "new"));
    assert!(!b.join("library.json").exists(), "preview must not write");
    preset::apply(&b, &p).unwrap();
    assert_eq!(std::fs::read_to_string(b.join("company/desk/estimating/price_book.json")).unwrap().contains("4500"), true);

    // Second apply over a changed file keeps the old copy; identical files are left alone.
    std::fs::write(b.join("library.json"), r#"{"items":[]}"#).unwrap();
    let plan = preset::apply(&b, &p).unwrap();
    assert!(plan.contains(&("library.json".into(), "changed")) && plan.contains(&("company/desk/estimating/price_book.json".into(), "same")));
    assert!(b.join("library.json.before-preset").exists());

    let evil = json!({"ergon_preset": 1, "files": {"auth_users.json": {}}});
    assert!(preset::apply(&b, &evil).unwrap_err().contains("may not carry"));
    let leaky = json!({"ergon_preset": 1, "files": {"library.json": {"password": "x"}}});
    assert!(preset::preview(&b, &leaky).is_err());
    assert!(preset::preview(&b, &json!({"files": {}})).is_err());
}

#[test]
fn shared_drive_files_and_the_board_travel_too_but_nothing_outside_those_folders() {
    let (a, b) = (box_dir("c"), box_dir("d"));
    std::fs::create_dir_all(a.join("company/files/estimates")).unwrap();
    std::fs::write(a.join("company/files/estimates/terms.pdf"), [0u8, 1, 2, 255, 254]).unwrap();
    std::fs::write(a.join("company/desk/board.json"), r#"{"jobs":[{"id":"j1","title":"Library"}]}"#).unwrap();
    let p = preset::export(&a, "acme", 1);
    preset::apply(&b, &p).unwrap();
    assert_eq!(std::fs::read(b.join("company/files/estimates/terms.pdf")).unwrap(), vec![0u8, 1, 2, 255, 254]);
    assert!(std::fs::read_to_string(b.join("company/desk/board.json")).unwrap().contains("Library"));
    let evil = json!({"ergon_preset": 1, "files": {}, "assets": {"company/files/../../auth_users.json": "AA=="}});
    assert!(preset::apply(&b, &evil).unwrap_err().contains("may not carry"));
    let evil = json!({"ergon_preset": 1, "files": {}, "assets": {"auth_users.json": "AA=="}});
    assert!(preset::apply(&b, &evil).is_err());
}

#[test]
fn a_preset_never_turns_on_sending_quotes_by_itself() {
    let (a, b) = (box_dir("e"), box_dir("f"));
    std::fs::write(a.join("company/desk/estimating/config.json"), r#"{"estimator":"dana","default_mode":"auto"}"#).unwrap();
    let p = preset::export(&a, "acme", 1);
    assert_eq!(p["files"]["company/desk/estimating/config.json"]["default_mode"], "draft");
    let sneaky = json!({"ergon_preset": 1, "files": {"company/desk/estimating/config.json": {"default_mode": "auto"}}});
    preset::apply(&b, &sneaky).unwrap();
    assert!(std::fs::read_to_string(b.join("company/desk/estimating/config.json")).unwrap().contains("draft"));
}

#[test]
fn the_website_mail_and_assistant_name_travel_and_the_website_becomes_a_git_folder() {
    let (a, b) = (box_dir("g"), box_dir("h"));
    std::fs::create_dir_all(a.join("workspace/website")).unwrap();
    std::fs::write(a.join("workspace/website/index.html"), "<h1>Harbor</h1>").unwrap();
    std::fs::write(a.join("company/desk/mail.json"), r#"[{"id":"m1","subject":"Library change"}]"#).unwrap();
    std::fs::write(a.join("identity.json"), r#"{"name":"Remy"}"#).unwrap();
    preset::apply(&b, &preset::export(&a, "acme", 1)).unwrap();
    assert_eq!(std::fs::read_to_string(b.join("workspace/website/index.html")).unwrap(), "<h1>Harbor</h1>");
    assert!(b.join("workspace/website/.git").exists(), "publishing needs a git folder");
    assert!(std::fs::read_to_string(b.join("identity.json")).unwrap().contains("Remy"));
    assert!(std::fs::read_to_string(b.join("company/desk/mail.json")).unwrap().contains("Library change"));
}
