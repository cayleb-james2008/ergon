//! How long chat is kept. An administrator sets the rule through the IT desk (`company/retention.json`);
//! once an hour Ergon deletes chat older than that for everyone, from the live threads and the archive.
//! Only chat is covered: what the agents learned from it (memory), files and company records stay.

use crate::tools::atomic_write_bytes;
use crate::{records, ChatMessage, Config, Person, SharedStore, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;

fn rule_path(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("retention.json")
}

/// Days of chat the company keeps, or `None` when it keeps everything.
pub fn chat_days(root: &Config) -> Option<u64> {
    let v: Value = serde_json::from_slice(&std::fs::read(rule_path(root)).ok()?).ok()?;
    v["chat_days"].as_u64().filter(|d| *d > 0)
}

pub fn set_chat_days(root: &Config, days: Option<u64>) -> Result<(), String> {
    atomic_write_bytes(&rule_path(root), json!({"chat_days": days}).to_string().as_bytes()).map_err(|e| e.to_string())
}

/// Old enough to go. A message with no time, or one carrying a card someone can still answer, stays.
fn is_old(m: &ChatMessage, cutoff_ms: u64) -> bool {
    m.ts_ms > 0 && m.ts_ms < cutoff_ms && m.ui_cards.is_empty()
}

/// Archived lines older than the cutoff. Lines that do not read as a message with a time are kept.
fn sweep_archive(dir: &Path, cutoff_ms: u64, dry: bool) -> usize {
    let path = dir.join("threads-archive.jsonl");
    lock_file!(path); // the archive is appended to while chat goes on
    let Ok(text) = std::fs::read_to_string(&path) else { return 0 };
    let old = |l: &str| serde_json::from_str::<Value>(l).ok().and_then(|v| v["ts_ms"].as_u64()).is_some_and(|t| t > 0 && t < cutoff_ms);
    let gone = text.lines().filter(|l| old(l)).count();
    if gone > 0 && !dry {
        let kept: String = text.lines().filter(|l| !old(l)).flat_map(|l| [l, "\n"]).collect();
        if atomic_write_bytes(&path, kept.as_bytes()).is_err() {
            return 0;
        }
    }
    gone
}

/// One person's chat past the cutoff, deleted unless `dry`. `open` is their live store when one is loaded.
fn sweep_person(dir: &Path, open: Option<&SharedStore>, cutoff_ms: u64, dry: bool) -> usize {
    let mut loaded;
    let mut guard;
    let store: &mut Store = match open {
        Some(s) => {
            guard = s.lock().unwrap_or_else(|e| e.into_inner());
            &mut guard
        }
        None => {
            loaded = Store::load(&dir.join("threads.json"));
            &mut loaded
        }
    };
    let mut gone = 0;
    for t in &mut store.threads {
        let n = t.messages.iter().filter(|m| is_old(m, cutoff_ms)).count();
        if n > 0 && !dry {
            t.messages.retain(|m| !is_old(m, cutoff_ms));
        }
        gone += n;
    }
    if gone > 0 && !dry {
        store.save();
    }
    gone + sweep_archive(dir, cutoff_ms, dry)
}

/// Deletes (or with `dry`, only counts) everyone's chat older than `days`. `open` holds the stores the server has loaded.
pub fn sweep(root: &Config, people: &[Person], open: &HashMap<String, SharedStore>, days: u64, dry: bool) -> usize {
    let cutoff = records::now_millis().saturating_sub(days * DAY_MS);
    people.iter().map(|p| sweep_person(&root.person_config(p).data_dir, open.get(&p.id), cutoff, dry)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    fn said(text: &str, days_ago: u64) -> ChatMessage {
        let mut m = ChatMessage::simple("user", text);
        m.ts_ms = records::now_millis() - days_ago * DAY_MS;
        m
    }

    #[test]
    fn old_chat_goes_from_the_open_store_and_the_archive_and_new_chat_stays() {
        let root = std::env::temp_dir().join(format!("ergon-retention-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("w"), memory_path: root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        let sam = Person { id: "sam".into(), name: "Sam".into(), role: String::new() };
        let dir = cfg.person_config(&sam).data_dir;
        std::fs::create_dir_all(&dir).unwrap();
        let mut store = Store::load(&dir.join("threads.json"));
        let mut asked = said("old but a card waits", 400);
        asked.ui_cards = vec![crate::contracts::UiCard::PermissionGateCard { id: "c1".into(), decision_id: "d1".into(), title: "Send?".into(), summary: "Send a note".into(), impact: String::new(), risk_tier: "low".into(), diff_preview: None, status: "pending".into() }];
        let mut undated = said("no time", 0);
        undated.ts_ms = 0;
        store.threads[0].messages = vec![said("long ago", 400), asked, undated, said("last week", 7)];
        store.save();
        let archived = |t: &str, days| json!({"id": t, "ts_ms": records::now_millis() - days * DAY_MS, "thread_id": "main"}).to_string();
        std::fs::write(dir.join("threads-archive.jsonl"), format!("{}\nnot json\n{}\n", archived("a1", 500), archived("a2", 10))).unwrap();
        let open = HashMap::from([("sam".to_string(), Arc::new(Mutex::new(store)))]);

        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &open, 90, true), 2, "a dry run only counts");
        assert_eq!(open["sam"].lock().unwrap().threads[0].messages.len(), 4);
        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &open, 90, false), 2);
        let left: Vec<String> = open["sam"].lock().unwrap().threads[0].messages.iter().map(|m| m.content.clone()).collect();
        assert_eq!(left, ["old but a card waits", "no time", "last week"]);
        assert_eq!(Store::load(&dir.join("threads.json")).threads[0].messages.len(), 3, "the file matches");
        let archive = std::fs::read_to_string(dir.join("threads-archive.jsonl")).unwrap();
        assert!(!archive.contains("a1") && archive.contains("a2") && archive.contains("not json"), "{archive}");
        // A person whose store is not loaded is swept from their files.
        std::fs::write(dir.join("threads-archive.jsonl"), archived("a3", 200) + "\n").unwrap();
        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &HashMap::new(), 90, false), 1);
    }

    #[test]
    fn the_rule_is_read_back_and_zero_means_keep_everything() {
        let root = std::env::temp_dir().join(format!("ergon-retention-rule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("w"), memory_path: root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        assert_eq!(chat_days(&cfg), None);
        set_chat_days(&cfg, Some(90)).unwrap();
        assert_eq!(chat_days(&cfg), Some(90));
        set_chat_days(&cfg, None).unwrap();
        assert_eq!(chat_days(&cfg), None);
    }
}
