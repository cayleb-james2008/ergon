//! Months of use must not make every write slower: the work log and the
//! decisions inbox keep a bounded live file and move older entries out,
//! without breaking the receipt chain or losing anything still open.

use ergon_rs::{receipts, records, Config};
use serde_json::Value;

fn cfg(tag: &str) -> Config {
    let root = std::env::temp_dir().join(format!("ergon-growth-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("w"),
        memory_path: root.join("data/memory.md"),
        model_base_url: String::new(),
        model_id: String::new(),
        api_key: None,
    };
    cfg.ensure_dirs().unwrap();
    cfg
}

#[test]
fn work_log_stays_bounded_and_the_receipt_chain_spans_the_archive() {
    let cfg = cfg("work");
    for i in 0..3_100 {
        records::append_work(&cfg, &format!("task {i}"), "done", &[], &format!("t{i}"), true);
    }
    let live = records::load_work(&cfg.data_dir);
    assert!(live.len() < 2_500, "live log has {} entries", live.len());
    assert_eq!(live.last().unwrap()["task"], "task 3099");
    assert_eq!(records::work_archive_paths(&cfg.data_dir).len(), 2);

    let chain = receipts::load_chain(&cfg.data_dir);
    assert_eq!(chain.len(), 3_100);
    assert_eq!(chain[0].task, "task 0");
    assert!(receipts::verify_chain(&chain).0, "chain must verify across segments");
    let rebuilt = receipts::build_chain(&receipts::load_raw_entries(&cfg.data_dir));
    assert_eq!(rebuilt.last().unwrap().sha256, chain.last().unwrap().sha256);

    // A crash after a segment was written but before the log named it:
    // the stray segment is ignored and the chain is unchanged.
    std::fs::write(cfg.data_dir.join("work-archive/00002.json"), r#"{"entries":[{"task":"stray"}]}"#).unwrap();
    assert_eq!(receipts::load_chain(&cfg.data_dir).len(), 3_100);
}

#[test]
fn decisions_inbox_archives_settled_ones_and_keeps_every_pending_one() {
    let cfg = cfg("decisions");
    let pending = records::add_decision(&cfg.data_dir, "question", "keep me", None, "t");
    for i in 0..1_600 {
        let id = records::add_decision(&cfg.data_dir, "question", &format!("q{i}"), None, "t");
        records::resolve_decision(&cfg, &id, false).unwrap();
    }
    let live = records::load_decisions(&cfg.data_dir);
    assert!(live.len() < 1_500, "live inbox has {} decisions", live.len());
    assert!(live.iter().any(|d| d["id"] == pending.as_str() && d["status"] == "pending"));
    let archived = std::fs::read_to_string(cfg.data_dir.join("decisions-archive.jsonl")).unwrap();
    let archived: Vec<Value> = archived.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(archived.len() + live.len(), 1_601);
    assert!(archived.iter().all(|d| d["status"] != "pending"));
}

#[test]
fn chat_threads_keep_recent_messages_and_archive_the_rest() {
    let cfg = cfg("threads");
    let path = cfg.data_dir.join("threads.json");
    let mut store = ergon_rs::Store::load(&path);
    store.ensure_main_session();
    for i in 0..450 {
        store.push("main", if i % 2 == 0 { "user" } else { "assistant" }, &format!("m{i}"));
    }
    let live = ergon_rs::Store::load(&path);
    let main = live.threads.iter().find(|t| t.id == "main").unwrap();
    assert!(main.messages.len() <= 400, "{} live messages", main.messages.len());
    assert_eq!(main.messages.last().unwrap().content, "m449");
    let archived = std::fs::read_to_string(cfg.data_dir.join("threads-archive.jsonl")).unwrap();
    assert_eq!(archived.lines().count() + main.messages.len(), 450);
    assert!(archived.lines().next().unwrap().contains("\"m0\""));
}

#[test]
fn search_index_after_a_task_reuses_unchanged_notes_in_memory() {
    let cfg = cfg("search");
    for i in 0..50 {
        std::fs::write(cfg.workspace_dir.join(format!("note{i}.md")), format!("note {i} marker_{i}")).unwrap();
    }
    let cache = ergon_rs::search::SearchCache::new();
    let get = || cache.get("p", &cfg.data_dir, &cfg.workspace_dir, &cfg.memory_path);
    assert_eq!(get().files.len(), 50);
    // The persisted vault is only a warm start: breaking it must not matter
    // while the previous index is still in memory.
    std::fs::write(cfg.data_dir.join("vault_index.json"), "{}").unwrap();
    std::fs::write(cfg.workspace_dir.join("new.md"), "fresh marker_new").unwrap();
    cache.invalidate("p");
    let idx = get();
    assert_eq!(idx.files.len(), 51);
    assert_eq!(idx.search_vault_chunks("marker_7", "", "exact", 5).len(), 1);
    assert_eq!(idx.search_vault_chunks("marker_new", "", "exact", 5).len(), 1);
}
