//! What an erase reaches beyond a person's own folder: their name, email address and ID in the shared company
//! records, and a short note of who was erased, kept where restoring a backup cannot undo it (`backups/erasures.json`),
//! so a restored backup is cleaned again. The IT desk's erase and `it_desk::replay_erasures` use it.

use crate::auth::AuthUser;
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: u64 = 64 << 20;
/// Folders under `company/` that hold other people's data or file contents, not records about the team.
const LEAVE_ALONE: [&str; 3] = ["imports", "files", "files-versions"];

/// Who an erase is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Who {
    pub person_id: String,
    pub user_id: String,
    pub name: String,
    pub email: String,
}

impl Who {
    pub fn of(user: &AuthUser) -> Who {
        Who { person_id: user.person_id.clone(), user_id: user.id.clone(), name: user.display_name.clone(), email: user.email.clone().unwrap_or_default() }
    }

    fn is_id(&self, s: &str) -> bool {
        s == self.person_id || s == self.user_id
    }
}

fn note_path(data_dir: &Path) -> PathBuf {
    data_dir.join("backups").join("erasures.json")
}

/// Everyone erased on this box, as far as the note goes.
pub fn noted(data_dir: &Path) -> Vec<Who> {
    let list: Vec<Value> = std::fs::read(note_path(data_dir)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    list.iter().map(|v| Who { person_id: text(v, "person_id"), user_id: text(v, "user_id"), name: text(v, "name"), email: text(v, "email") }).filter(|w| !w.person_id.is_empty()).collect()
}

/// Writes down that this person is being erased. Done before anything is deleted, so a crash half way is still cleaned
/// up by the next restore.
pub fn note(data_dir: &Path, who: &Who) -> Result<(), String> {
    let path = note_path(data_dir);
    lock_file!(path);
    let mut all = noted(data_dir);
    if all.iter().any(|w| w.person_id == who.person_id) {
        return Ok(());
    }
    all.push(who.clone());
    let rows: Vec<Value> = all.iter().map(|w| json!({"person_id": w.person_id, "user_id": w.user_id, "name": w.name, "email": w.email})).collect();
    let bytes = serde_json::to_vec_pretty(&rows).map_err(|e| e.to_string())?;
    atomic_write_bytes_with_mode(&path, &bytes, Some(0o600)).map_err(|e| format!("could not note the erasure: {e}"))
}

/// A name for a person who is gone: the same everywhere it replaces their ID, and not made from anything about them.
pub fn alias() -> String {
    let mut raw = [0u8; 3];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut raw).expect("OS randomness is available");
    format!("former-{}", raw.iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// Replaces `needle` wherever it appears in `text`, ignoring ASCII case. True when something changed.
fn replace_ci(text: &mut String, needle: &str, with: &str) -> bool {
    let (hay, n) = (text.to_ascii_lowercase(), needle.to_ascii_lowercase());
    if n.is_empty() || !hay.contains(&n) {
        return false;
    }
    let (mut out, mut at) = (String::new(), 0);
    while let Some(i) = hay[at..].find(&n) {
        out.push_str(&text[at..at + i]);
        out.push_str(with);
        at += i + n.len();
    }
    out.push_str(&text[at..]);
    *text = out;
    true
}

/// Their ID, wherever a record holds it; their email address and full name inside free text.
/// A one-word name is left alone in free text: it could be any word.
fn scrub(v: &mut Value, who: &Who, alias: &str) -> bool {
    match v {
        Value::String(s) => {
            if who.is_id(s) {
                *s = alias.to_string();
                return true;
            }
            let mut changed = !who.email.is_empty() && replace_ci(s, &who.email, "(address removed)");
            if who.name.trim().contains(' ') && who.name.trim().len() >= 5 {
                changed |= replace_ci(s, who.name.trim(), "a former team member");
            }
            changed
        }
        Value::Array(a) => a.iter_mut().fold(false, |c, x| scrub(x, who, alias) | c),
        Value::Object(m) => {
            let mut changed = false;
            for k in m.keys().filter(|k| who.is_id(k)).cloned().collect::<Vec<_>>() {
                if let Some(x) = m.remove(&k) {
                    m.insert(alias.to_string(), x);
                    changed = true;
                }
            }
            m.values_mut().fold(changed, |c, x| scrub(x, who, alias) | c)
        }
        _ => false,
    }
}

/// Rewrites one `.json` or `.jsonl` file when it names the person. A line that is not JSON stays as it is.
fn scrub_file(path: &Path, who: &Who, alias: &str) -> bool {
    lock_file!(path);
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let jsonl = path.extension().is_some_and(|e| e == "jsonl");
    let mut changed = false;
    let out = if jsonl {
        let lines: Vec<String> = text.lines().map(|l| match serde_json::from_str::<Value>(l) {
            Ok(mut v) => {
                let hit = scrub(&mut v, who, alias);
                changed |= hit;
                if hit { v.to_string() } else { l.to_string() }
            }
            Err(_) => l.to_string(),
        }).collect();
        lines.join("\n") + "\n"
    } else {
        let Ok(mut v) = serde_json::from_str::<Value>(&text) else { return false };
        changed = scrub(&mut v, who, alias);
        serde_json::to_string_pretty(&v).unwrap_or_default()
    };
    #[cfg(unix)]
    let mode = { use std::os::unix::fs::PermissionsExt; std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777) };
    #[cfg(not(unix))]
    let mode = None;
    changed && atomic_write_bytes_with_mode(path, out.as_bytes(), mode).is_ok()
}

fn json_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(t) = e.file_type() else { continue };
        let name = e.file_name().to_string_lossy().into_owned();
        if t.is_dir() && depth < 4 && !LEAVE_ALONE.contains(&name.as_str()) {
            json_files(&e.path(), depth + 1, out);
        } else if t.is_file() && (name.ends_with(".json") || name.ends_with(".jsonl")) && e.metadata().is_ok_and(|m| m.len() <= MAX_FILE_BYTES) {
            out.push(e.path());
        }
    }
}

/// Replaces the person with `alias` in every shared record: the company folder (notes, mail log, files list, change
/// records, desk cases) and the spaces. Imported data tables and file contents are not read. How many files changed.
pub fn scrub_shared(data_dir: &Path, who: &Who, alias: &str) -> usize {
    let mut files = Vec::new();
    json_files(&data_dir.join("company"), 0, &mut files);
    json_files(&data_dir.join("spaces"), 2, &mut files);
    // The desk and the company files list each keep their own lock for a load-change-save.
    crate::shared_files::locked(|| crate::desk::with_lock(|| files.iter().filter(|f| scrub_file(f, who, alias)).count()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lee() -> Who {
        Who { person_id: "lee-leaver".into(), user_id: "u-1".into(), name: "Lee Leaver".into(), email: "lee@demo.example".into() }
    }

    #[test]
    fn the_id_goes_everywhere_and_the_name_and_address_go_from_free_text_only() {
        let mut v = json!({
            "owner": "lee-leaver", "author_person_id": "lee-leaver", "by": "sam-successor",
            "scores": {"lee-leaver": 3, "sam-successor": 1},
            "reason": "Billing is Lee Leaver's job; write LEE@demo.example. Thanks, Lee.",
            "list": ["u-1", "u-10"], "n": 4
        });
        assert!(scrub(&mut v, &lee(), "former-ab12cd"));
        assert_eq!(v["owner"], "former-ab12cd");
        assert_eq!(v["author_person_id"], "former-ab12cd");
        assert_eq!(v["by"], "sam-successor", "someone else's ID stays");
        assert_eq!(v["scores"], json!({"former-ab12cd": 3, "sam-successor": 1}));
        assert_eq!(v["reason"], "Billing is a former team member's job; write (address removed). Thanks, Lee.", "first name alone is not touched");
        assert_eq!(v["list"], json!(["former-ab12cd", "u-10"]), "only an exact ID matches");
        let mut other = json!({"note": "nothing here"});
        assert!(!scrub(&mut other, &lee(), "former-ab12cd"));
        let mut one_word = Who { name: "Admin".into(), ..lee() };
        one_word.email.clear();
        let mut v = json!({"note": "ask the admin to approve"});
        assert!(!scrub(&mut v, &one_word, "former-ab12cd"), "a one-word name could be any word");
    }

    #[test]
    fn shared_files_are_rewritten_with_their_mode_and_imports_are_left_alone() {
        let d = std::env::temp_dir().join(format!("ergon-erasure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("company/desk")).unwrap();
        std::fs::create_dir_all(d.join("company/imports")).unwrap();
        std::fs::write(d.join("company/desk/mail.json"), r#"[{"owner":"lee-leaver","subject":"hi"}]"#).unwrap();
        std::fs::write(d.join("company/imports/crm.json"), r#"{"customer":"Lee Leaver"}"#).unwrap();
        std::fs::write(d.join("company/audit.jsonl"), "{\"by\":\"lee-leaver\"}\nnot json\n{\"by\":\"sam\"}\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(d.join("company/desk/mail.json"), std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert_eq!(scrub_shared(&d, &lee(), "former-ab12cd"), 2);
        let mail = std::fs::read_to_string(d.join("company/desk/mail.json")).unwrap();
        assert!(mail.contains("former-ab12cd") && !mail.contains("lee-leaver"), "{mail}");
        assert_eq!(std::fs::read_to_string(d.join("company/imports/crm.json")).unwrap(), r#"{"customer":"Lee Leaver"}"#, "imported customer data is not read");
        assert_eq!(std::fs::read_to_string(d.join("company/audit.jsonl")).unwrap(), "{\"by\":\"former-ab12cd\"}\nnot json\n{\"by\":\"sam\"}\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(d.join("company/desk/mail.json")).unwrap().permissions().mode() & 0o777, 0o600, "a private file stays private");
        }
        assert_eq!(scrub_shared(&d, &lee(), "former-ab12cd"), 0, "nothing left to change");
    }

    #[test]
    fn the_note_of_who_was_erased_is_kept_once_and_read_back() {
        let d = std::env::temp_dir().join(format!("ergon-erasure-note-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(noted(&d).is_empty());
        note(&d, &lee()).unwrap();
        note(&d, &lee()).unwrap();
        assert_eq!(noted(&d), vec![lee()]);
        assert_ne!(alias(), alias(), "each erase gets its own name");
    }
}
