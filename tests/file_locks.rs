//! Locks are kept per file, not per process: many people (and many companies) saving at once lose
//! nothing and never wait on each other, and the state each lock guards stays whole.

use ergon_rs::auth::Role;
use ergon_rs::{connections, secret_store, shared_files, voice_vocab};
use serde_json::json;
use std::path::PathBuf;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ergon-file-locks-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn saves_to_one_file_from_many_threads_all_land() {
    let root = dir("same-file");
    std::thread::scope(|s| {
        for i in 0..24 {
            let root = &root;
            s.spawn(move || {
                shared_files::write(root, Role::Admin, "ann", &format!("f{i}.txt"), b"x", None).unwrap();
                secret_store::set_secret(root, &format!("plugin:k{i}"), "v").unwrap();
                voice_vocab::run(root, "ann", true, &json!({"action": "add", "word": format!("Okafor {}", "ABCDEFGHIJKLMNOPQRSTUVWX".chars().nth(i).unwrap())})).unwrap();
            });
        }
        for card in ["m365", "teams", "google", "slack", "quickbooks", "email"] {
            let root = &root;
            s.spawn(move || connections::set_access(root, card, "read_only").unwrap());
        }
    });
    assert_eq!(shared_files::list(&root, Role::Admin, "ann", "").len(), 24, "a saved file was lost");
    assert_eq!(secret_store::load_prefix_secrets(&root, "plugin:").unwrap().len(), 24, "a saved secret was lost");
    let words = voice_vocab::run(&root, "ann", true, &json!({"action": "list"})).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&words).unwrap()["words"].as_array().unwrap().len(), 24, "a taught word was lost");
    for card in ["m365", "teams", "google", "slack", "quickbooks", "email"] {
        assert_eq!(connections::access(&root, card), "read_only", "{card} access was lost");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn many_companies_in_one_process_save_side_by_side() {
    let roots: Vec<PathBuf> = (0..12).map(|i| dir(&format!("co{i}"))).collect();
    std::thread::scope(|s| {
        for root in &roots {
            s.spawn(move || {
                for i in 0..10 {
                    shared_files::write(root, Role::Admin, "ann", &format!("f{i}.txt"), b"x", None).unwrap();
                    secret_store::set_secret(root, &format!("k{i}"), "v").unwrap();
                }
            });
        }
    });
    for root in &roots {
        assert_eq!(shared_files::list(root, Role::Admin, "ann", "").len(), 10);
        assert_eq!(secret_store::get_secret(root, "k9").unwrap().as_deref(), Some("v"));
        let _ = std::fs::remove_dir_all(root);
    }
}
