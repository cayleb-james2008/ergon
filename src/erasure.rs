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

/// The text of a `.json` or `.jsonl` file with the person scrubbed out, or None when it does not name them.
/// A line that is not JSON stays as it is.
fn scrub_text(text: &str, jsonl: bool, who: &Who, alias: &str) -> Option<String> {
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
        let mut v = serde_json::from_str::<Value>(text).ok()?;
        changed = scrub(&mut v, who, alias);
        serde_json::to_string_pretty(&v).unwrap_or_default()
    };
    changed.then_some(out)
}

/// The IT desk keeps its approvals (the joiner, leaver, export and erase checklists, with the names and addresses in them)
/// in the asking administrator's own folder. Only those are cleaned: any other approval is that person's own.
fn scrub_approvals(text: &str, jsonl: bool, who: &Who, alias: &str) -> Option<String> {
    let desk = |d: &mut Value| d["kind"] == crate::it_desk::KIND && scrub(d, who, alias);
    if jsonl {
        let mut changed = false;
        let lines: Vec<String> = text.lines().map(|l| {
            let Ok(mut d) = serde_json::from_str::<Value>(l) else { return l.to_string() };
            if desk(&mut d) { changed = true; d.to_string() } else { l.to_string() }
        }).collect();
        return changed.then(|| lines.join("\n") + "\n");
    }
    let mut v = serde_json::from_str::<Value>(text).ok()?;
    let list = if v.is_array() { v.as_array_mut() } else { v["decisions"].as_array_mut() }?;
    let changed = list.iter_mut().fold(false, |c, d| desk(d) | c);
    changed.then(|| serde_json::to_string_pretty(&v).unwrap_or_default())
}

fn is_approvals_file(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    matches!(parts.as_slice(), ["people", _, "decisions.json" | "decisions-archive.jsonl"])
}

fn scrub_file(path: &Path, who: &Who, alias: &str, approvals: bool) -> bool {
    lock_file!(path);
    let Ok(text) = std::fs::read_to_string(path) else { return false };
    let jsonl = path.extension().is_some_and(|e| e == "jsonl");
    let Some(out) = (if approvals { scrub_approvals(&text, jsonl, who, alias) } else { scrub_text(&text, jsonl, who, alias) }) else { return false };
    #[cfg(unix)]
    let mode = { use std::os::unix::fs::PermissionsExt; std::fs::metadata(path).ok().map(|m| m.permissions().mode() & 0o777) };
    #[cfg(not(unix))]
    let mode = None;
    atomic_write_bytes_with_mode(path, out.as_bytes(), mode).is_ok()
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
    // The desk keeps one lock for a load-change-save over its files; every file is also locked while it is rewritten
    // (the company files list is one of them, under the same key its own writers use).
    let approvals: Vec<PathBuf> = std::fs::read_dir(data_dir.join("people")).into_iter().flatten().flatten()
        .flat_map(|p| ["decisions.json", "decisions-archive.jsonl"].map(|f| p.path().join(f)))
        .filter(|f| f.is_file()).collect();
    lock_file!(data_dir.join("company").join("desk")); // the desk's own lock (desk::desk_dir)
    files.iter().filter(|f| scrub_file(f, who, alias, false)).count() + approvals.iter().filter(|f| scrub_file(f, who, alias, true)).count()
}

/// One file of an older backup (`rel` is its path in the data folder) as it would read after an erase: the person's own
/// folder and any saved export of their data are left out (None), their account, keys, people-list and directory entries
/// are removed, and the shared records and the IT desk's approvals are scrubbed as `scrub_shared` does. Anything else comes back as it was.
pub fn clean_member(rel: &str, bytes: Vec<u8>, who: &Who, alias: &str) -> Option<Vec<u8>> {
    if rel.starts_with(&format!("people/{}/", who.person_id)) {
        return None;
    }
    let parts: Vec<&str> = rel.split('/').collect();
    let (dirs, file) = (&parts[..parts.len() - 1], parts[parts.len() - 1]);
    // An export of their data, saved in an administrator's own files.
    if matches!(dirs, ["people", _, "workspace", "Data exports"]) && file.starts_with(&crate::it_desk::export_prefix(&who.name)) && file.ends_with(".zip") {
        return None;
    }
    if is_approvals_file(rel) {
        let out = std::str::from_utf8(&bytes).ok().and_then(|t| scrub_approvals(t, file.ends_with(".jsonl"), who, alias));
        return Some(out.map_or(bytes, String::into_bytes));
    }
    let email = Some(who.email.as_str()).filter(|m| !m.is_empty());
    let is_them = |e: &Value| ["id", "person_id", "user_id"].iter().any(|k| e[*k].as_str().is_some_and(|x| who.is_id(x))) || email.is_some_and(|m| e["email"].as_str().is_some_and(|x| x.eq_ignore_ascii_case(m)));
    // (list inside the file, or None for a bare list)
    let list = match rel {
        "auth_users.json" => Some(Some("users")),
        "auth_sessions.json" => Some(Some("sessions")),
        "api_keys.json" => Some(Some("keys")),
        "people.json" => Some(Some("people")),
        "company/desk/directory.json" => Some(None),
        _ => None,
    };
    if let Some(key) = list {
        let Ok(mut v) = serde_json::from_slice::<Value>(&bytes) else { return Some(bytes) };
        let items = match key { Some(k) => v[k].as_array_mut(), None => v.as_array_mut() };
        let Some(items) = items else { return Some(bytes) };
        let before = items.len();
        items.retain(|e| !is_them(e));
        if items.len() == before {
            return Some(bytes);
        }
        if rel == "people.json" && v["active"] == who.person_id.as_str() {
            v["active"] = v["people"][0]["id"].clone();
        }
        return Some(serde_json::to_vec_pretty(&v).unwrap_or(bytes));
    }
    let shared = matches!(dirs.first(), Some(&"company") | Some(&"spaces")) && !dirs.iter().any(|d| LEAVE_ALONE.contains(d));
    let jsonl = file.ends_with(".jsonl");
    if !shared || !(jsonl || file.ends_with(".json")) || bytes.len() as u64 > MAX_FILE_BYTES {
        return Some(bytes);
    }
    let Some(out) = std::str::from_utf8(&bytes).ok().and_then(|t| scrub_text(t, jsonl, who, alias)) else { return Some(bytes) };
    Some(out.into_bytes())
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
    fn an_older_backups_files_read_as_they_would_after_an_erase() {
        let clean = |rel: &str, body: &str| clean_member(rel, body.as_bytes().to_vec(), &lee(), "former-ab12cd").map(|b| String::from_utf8(b).unwrap());
        assert_eq!(clean("people/lee-leaver/workspace/bid.txt", "Harbor"), None, "their own folder is left out");
        assert_eq!(clean("people/sam-successor/workspace/bid.txt", "Harbor").as_deref(), Some("Harbor"));
        let users = clean("auth_users.json", r#"{"version":1,"users":[{"id":"u-1","person_id":"lee-leaver","email":"lee@demo.example"},{"id":"u-2","person_id":"sam-successor","email":"sam@demo.example"}]}"#).unwrap();
        assert!(!users.contains("u-1") && users.contains("u-2"), "{users}");
        let people = clean("people.json", r#"{"people":[{"id":"lee-leaver"},{"id":"sam-successor"}],"active":"lee-leaver"}"#).unwrap();
        assert!(people.contains("sam-successor") && !people.contains("lee-leaver"), "{people}");
        assert!(people.contains(r#""active": "sam-successor""#), "the active person moves on: {people}");
        let keys = clean("api_keys.json", r#"{"keys":[{"person_id":"lee-leaver"},{"person_id":"sam-successor"}]}"#).unwrap();
        assert!(!keys.contains("lee-leaver") && keys.contains("sam-successor"));
        let sessions = clean("auth_sessions.json", r#"{"sessions":[{"user_id":"u-1"},{"user_id":"u-2"}]}"#).unwrap();
        assert!(!sessions.contains("u-1") && sessions.contains("u-2"));
        let dir = clean("company/desk/directory.json", r#"[{"id":"lee-leaver","email":"lee@demo.example"},{"id":"sam-successor","email":"sam@demo.example"}]"#).unwrap();
        assert!(!dir.contains("lee") && dir.contains("sam-successor"), "{dir}");
        let mail = clean("company/desk/mail.json", r#"[{"owner":"lee-leaver","subject":"Bid from Lee Leaver"}]"#).unwrap();
        assert!(mail.contains("former-ab12cd") && mail.contains("a former team member") && !mail.contains("Lee"), "{mail}");
        let same = r#"{"customer":"Lee Leaver"}"#;
        assert_eq!(clean("company/imports/crm.json", same).as_deref(), Some(same), "imports are not read");
        assert_eq!(clean("company/files/notes.json", same).as_deref(), Some(same), "file contents are not read");
        assert_eq!(clean("workspace/readme.txt", "Lee Leaver").as_deref(), Some("Lee Leaver"));
        assert_eq!(clean("company/desk/mail.json", "[]").as_deref(), Some("[]"), "an untouched file keeps its exact bytes");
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
