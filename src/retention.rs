//! How long chat, mail copies and files are kept. An administrator sets a rule for each through the IT desk
//! (`company/retention.json`); once an hour Ergon deletes what is older than that for everyone.
//! Chat goes from the live threads and the archive, mail copies from the shared routing log (and the customer
//! text saved in estimate cases), files from everyone's workspace and the company files, with their older copies.
//! What the agents learned from them (memory) and company records stay.

use crate::tools::atomic_write_bytes;
use crate::{records, ChatMessage, Config, Person, SharedStore, Store};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;

/// What a rule covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Chat,
    Mail,
    Files,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Chat, Kind::Mail, Kind::Files];

    /// Reads what an agent wrote; nothing means chat, as before mail and files had rules.
    pub fn parse(raw: &str) -> Option<Kind> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "chat" => Some(Kind::Chat),
            "mail" | "email" | "emails" => Some(Kind::Mail),
            "files" | "file" => Some(Kind::Files),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Kind::Chat => "chat",
            Kind::Mail => "mail",
            Kind::Files => "files",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Kind::Chat => "chat_days",
            Kind::Mail => "mail_days",
            Kind::Files => "file_days",
        }
    }
}

fn rule_path(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("retention.json")
}

fn rules(root: &Config) -> Value {
    std::fs::read(rule_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}))
}

/// Days the company keeps this kind of data, or `None` when it keeps everything.
pub fn days(root: &Config, kind: Kind) -> Option<u64> {
    rules(root)[kind.key()].as_u64().filter(|d| *d > 0)
}

pub fn set_days(root: &Config, kind: Kind, days: Option<u64>) -> Result<(), String> {
    lock_file!(rule_path(root));
    let mut all = rules(root);
    all[kind.key()] = json!(days);
    atomic_write_bytes(&rule_path(root), all.to_string().as_bytes()).map_err(|e| e.to_string())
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

/// Files in a workspace not changed since the cutoff, deleted unless `dry`. Hidden files and folders are the app's own and stay;
/// a folder this empties goes too.
fn sweep_workspace(dir: &Path, cutoff_ms: u64, dry: bool) -> usize {
    let mut gone = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if m.is_dir() {
            let n = sweep_workspace(&e.path(), cutoff_ms, dry);
            gone += n;
            if n > 0 && !dry {
                let _ = std::fs::remove_dir(e.path()); // only succeeds when nothing is left in it
            }
        } else if m.is_file() {
            let changed = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64);
            if changed.is_some_and(|t| t < cutoff_ms) && (dry || std::fs::remove_file(e.path()).is_ok()) {
                gone += 1;
            }
        }
    }
    gone
}

/// Deletes (or with `dry`, only counts) what is older than `days` of one kind, for everyone.
/// `open` holds the chat stores the server has loaded.
pub fn sweep(root: &Config, people: &[Person], open: &HashMap<String, SharedStore>, kind: Kind, days: u64, dry: bool) -> usize {
    let cutoff = records::now_millis().saturating_sub(days * DAY_MS);
    match kind {
        Kind::Chat => people.iter().map(|p| sweep_person(&root.person_config(p).data_dir, open.get(&p.id), cutoff, dry)).sum(),
        Kind::Mail => crate::desk::mail::expire(root, cutoff, dry) + crate::desk::estimating::expire_requests(root, cutoff, dry),
        Kind::Files => people.iter().map(|p| sweep_workspace(&root.person_config(p).workspace_dir, cutoff, dry)).sum::<usize>() + crate::shared_files::expire(&root.data_dir, cutoff, dry),
    }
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
        asked.ui_cards = vec![crate::contracts::UiCard::PermissionGateCard { id: "c1".into(), decision_id: "d1".into(), title: "Send?".into(), summary: "Send a note".into(), impact: String::new(), risk_tier: "low".into(), diff_preview: None, status: "pending".into(), yes: String::new(), group: String::new() }];
        let mut undated = said("no time", 0);
        undated.ts_ms = 0;
        store.threads[0].messages = vec![said("long ago", 400), asked, undated, said("last week", 7)];
        store.save();
        let archived = |t: &str, days| json!({"id": t, "ts_ms": records::now_millis() - days * DAY_MS, "thread_id": "main"}).to_string();
        std::fs::write(dir.join("threads-archive.jsonl"), format!("{}\nnot json\n{}\n", archived("a1", 500), archived("a2", 10))).unwrap();
        let open = HashMap::from([("sam".to_string(), Arc::new(Mutex::new(store)))]);

        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &open, Kind::Chat, 90, true), 2, "a dry run only counts");
        assert_eq!(open["sam"].lock().unwrap().threads[0].messages.len(), 4);
        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &open, Kind::Chat, 90, false), 2);
        let left: Vec<String> = open["sam"].lock().unwrap().threads[0].messages.iter().map(|m| m.content.clone()).collect();
        assert_eq!(left, ["old but a card waits", "no time", "last week"]);
        assert_eq!(Store::load(&dir.join("threads.json")).threads[0].messages.len(), 3, "the file matches");
        let archive = std::fs::read_to_string(dir.join("threads-archive.jsonl")).unwrap();
        assert!(!archive.contains("a1") && archive.contains("a2") && archive.contains("not json"), "{archive}");
        // A person whose store is not loaded is swept from their files.
        std::fs::write(dir.join("threads-archive.jsonl"), archived("a3", 200) + "\n").unwrap();
        assert_eq!(sweep(&cfg, std::slice::from_ref(&sam), &HashMap::new(), Kind::Chat, 90, false), 1);
    }

    #[test]
    fn each_rule_is_read_back_on_its_own_and_zero_means_keep_everything() {
        let root = std::env::temp_dir().join(format!("ergon-retention-rule-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("w"), memory_path: root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        assert_eq!(Kind::ALL.map(|k| days(&cfg, k)), [None, None, None]);
        set_days(&cfg, Kind::Chat, Some(90)).unwrap();
        set_days(&cfg, Kind::Files, Some(730)).unwrap();
        assert_eq!(Kind::ALL.map(|k| days(&cfg, k)), [Some(90), None, Some(730)], "one rule does not touch another");
        set_days(&cfg, Kind::Chat, None).unwrap();
        assert_eq!(Kind::ALL.map(|k| days(&cfg, k)), [None, None, Some(730)]);
        assert_eq!((Kind::parse(""), Kind::parse("Email"), Kind::parse("files"), Kind::parse("photos")), (Some(Kind::Chat), Some(Kind::Mail), Some(Kind::Files), None));
    }

    #[test]
    fn a_workspace_loses_only_files_nobody_changed_since_the_cutoff() {
        let root = std::env::temp_dir().join(format!("ergon-retention-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("bids/old")).unwrap();
        std::fs::create_dir_all(root.join(".app")).unwrap();
        let put = |rel: &str, days_ago: u64| {
            let f = root.join(rel);
            std::fs::write(&f, rel).unwrap();
            std::fs::File::options().write(true).open(&f).unwrap().set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(days_ago * 86_400)).unwrap();
        };
        put("bids/old/harbor.txt", 800);
        put("bids/recent.txt", 5);
        put("notes.txt", 800);
        put(".app/state.json", 800);
        let cutoff = records::now_millis() - 730 * DAY_MS;
        assert_eq!(sweep_workspace(&root, cutoff, true), 2, "a dry run only counts");
        assert!(root.join("notes.txt").exists());
        assert_eq!(sweep_workspace(&root, cutoff, false), 2);
        assert!(!root.join("notes.txt").exists() && !root.join("bids/old").exists(), "the file and the folder it emptied are gone");
        assert!(root.join("bids/recent.txt").exists() && root.join(".app/state.json").exists(), "new files and the app's own hidden files stay");
    }
}
