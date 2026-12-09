//! Office desk: the shared-database tools that serve different people in one
//! company. `estimating` turns a customer's change email into a priced reply
//! and an amended contract; `mail` makes every employee's agent read the whole
//! company's mail log and route it to whoever owns it. State lives under
//! `<data_dir>/company/desk/` so every person's agent sees the same records.

pub mod board;
pub mod estimating;
pub mod inbox;
pub mod leads;
pub mod mail;
pub mod orders;

use crate::Config;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub(crate) fn with_lock<T>(root: &Config, f: impl FnOnce() -> T) -> T {
    lock_file!(desk_dir(root));
    f()
}

pub fn desk_dir(root: &Config) -> PathBuf {
    root.data_dir.join("company").join("desk")
}

/// Optional company library app IDs that enable the office desk suite.
pub const SUITE_APP_IDS: &[&str] = &["desk-suite", "office-desk", "warehouse-board"];

pub fn suite_marker_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("desk").join("suite.json")
}

/// Record that the optional office desk suite has been installed for this company.
pub fn mark_installed(root_data_dir: &Path, app_id: &str) -> Result<(), String> {
    let path = suite_marker_path(root_data_dir);
    write(
        &path,
        &json!({
            "enabled": true,
            "app": app_id,
        }),
    )
}

/// True when `company/desk/` already exists on disk with any data or config files.
pub fn has_desk_data(root_data_dir: &Path) -> bool {
    let dir = root_data_dir.join("company").join("desk");
    dir.is_dir()
        && std::fs::read_dir(&dir)
            .ok()
            .is_some_and(|mut rd| rd.next().is_some())
}

fn suite_json_has_desk(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    v["installed"]
        .as_array()
        .is_some_and(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .any(|id| SUITE_APP_IDS.contains(&id))
        })
}

fn library_has_auto_install_desk(root_data_dir: &Path) -> bool {
    let path = crate::library::Library::path(root_data_dir);
    let Ok(text) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    v["items"]
        .as_array()
        .is_some_and(|arr| {
            arr.iter().any(|it| {
                it["auto_install"] == true
                    && it["retired"] != true
                    && it["id"]
                        .as_str()
                        .is_some_and(|id| SUITE_APP_IDS.contains(&id))
            })
        })
}

/// True when the company has the optional office desk library app installed
/// (either in `suite_items`, any person's `suite.json`, `auto_install` in
/// `library.json`) OR has existing `company/desk/` data/config on disk.
pub fn is_enabled(root_data_dir: &Path, suite_items: &[crate::library::LibraryItem]) -> bool {
    if suite_items
        .iter()
        .any(|i| SUITE_APP_IDS.contains(&i.id.as_str()))
    {
        return true;
    }
    if has_desk_data(root_data_dir) {
        return true;
    }
    if library_has_auto_install_desk(root_data_dir) {
        return true;
    }
    if suite_json_has_desk(&crate::library::suite_path(root_data_dir)) {
        return true;
    }
    let people_dir = root_data_dir.join("people");
    if let Ok(rd) = std::fs::read_dir(people_dir) {
        for entry in rd.flatten() {
            if suite_json_has_desk(&crate::library::suite_path(&entry.path())) {
                return true;
            }
        }
    }
    false
}

/// Same check as `is_enabled`, also checking a specific person's `suite.json`.
pub fn is_enabled_for_person(root_data_dir: &Path, person_data_dir: &Path) -> bool {
    suite_json_has_desk(&crate::library::suite_path(person_data_dir))
        || is_enabled(root_data_dir, &[])
}

pub(crate) fn read(path: &Path, default: Value) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(default)
}

pub(crate) fn write(path: &Path, v: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(v).map_err(|e| e.to_string())?;
    crate::tools::atomic_write_bytes(path, &bytes).map_err(|e| e.to_string())
}

pub(crate) fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// Whole dollars and cents, e.g. 1234567 -> "$12,345.67"; negatives get a leading "-".
pub fn money(cents: i64) -> String {
    let abs = cents.unsigned_abs();
    let (d, c) = (abs / 100, abs % 100);
    let digits = d.to_string();
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{}${out}.{c:02}", if cents < 0 { "-" } else { "" })
}

/// An inbound email as the mail connector hands it over.
#[derive(Clone, Debug, Default)]
pub struct Mail {
    pub from: String,
    pub to: String,
    pub subject: String,
    pub body: String,
}

impl Mail {
    pub fn from_json(v: &Value) -> Result<Mail, String> {
        let m = Mail {
            from: s(v, "from").trim().to_string(),
            to: s(v, "to").trim().to_string(),
            subject: s(v, "subject").trim().to_string(),
            body: s(v, "body").to_string(),
        };
        if m.from.is_empty() || m.to.is_empty() || (m.subject.is_empty() && m.body.is_empty()) {
            return Err("mail needs from, to, and a subject or body".to_string());
        }
        Ok(m)
    }
    pub fn to_json(&self) -> Value {
        json!({"from": self.from, "to": self.to, "subject": self.subject, "body": self.body})
    }
}

fn person_of(root: &Config, id: &str) -> Option<crate::Person> {
    let e = mail::directory(root).into_iter().find(|e| s(e, "id") == id)?;
    Some(crate::Person { id: id.to_string(), name: s(&e, "name").to_string(), role: s(&e, "role").to_string() })
}

/// A directory member's own config (their data dir holds their connectors and approvals).
pub fn estimator_cfg_for(root: &Config, id: &str) -> Result<Config, String> {
    Ok(root.person_config(&person_of(root, id).ok_or("no such employee in the directory")?))
}

/// The person id of the configured estimator ("" before estimating is set up).
pub fn estimator_id(root: &Config) -> String {
    let c = read(&desk_dir(root).join("estimating").join("config.json"), Value::Null);
    s(&c, "estimator").to_string()
}

/// The configured estimator's config.
pub fn estimator_cfg(root: &Config) -> Result<Config, String> {
    estimator_cfg_for(root, &estimator_id(root))
}

fn maybe_emit_mail_signals(root: &Config, mail: &Mail) {
    if crate::signal_triggers::has_enabled_rules(&root.data_dir) {
        let lib = std::sync::Arc::new(std::sync::Mutex::new(crate::library::Library::load(&root.data_dir)));
        let _ = crate::signal_triggers::emit_for_inbound_mail(
            root,
            &lib,
            &mail.from,
            &mail.to,
            &mail.subject,
            &mail.body,
            true,
        );
    }
}

/// One email arrives at someone's mailbox. A reply to a quote goes straight to
/// the estimating case; anything else is routed to its owner, and if the owner
/// is the estimator, estimating decides whether it is a change request (in any language) and starts there.
pub fn inbound(root: &Config, mail: &Mail) -> Result<Value, String> {
    let est_cfg = estimator_cfg(root);
    if let Ok(est) = &est_cfg {
        if estimating::is_case_reply(root, mail) {
            let out = json!({"kind": "estimate_reply", "case": estimating::handle_reply(root, est, mail)?});
            maybe_emit_mail_signals(root, mail);
            return Ok(out);
        }
    }
    if let Ok(est) = &est_cfg {
        if leads::is_lead(root, mail) {
            let out = json!({"kind": "lead", "case": leads::handle(root, est, mail)?});
            maybe_emit_mail_signals(root, mail);
            return Ok(out);
        }
    }
    let entry = mail::route(root, mail, 0)?;
    let mut out = json!({"kind": "mail", "routing": entry});
    if let Ok(est) = est_cfg {
        let cfg = read(&desk_dir(root).join("estimating").join("config.json"), Value::Null);
        // Whether it is a change request is for estimating to say, in any language, from a customer with a job or not.
        if s(&entry, "owner") == s(&cfg, "estimator") {
            let case = estimating::handle_request(root, &est, s(&cfg, "default_mode"), mail)?;
            if !case.is_null() {
                out["estimating"] = case;
            }
        }
    }
    maybe_emit_mail_signals(root, mail);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::money;
    #[test]
    fn money_groups_thousands_and_signs() {
        assert_eq!(money(1234567), "$12,345.67");
        assert_eq!(money(-7500), "-$75.00");
        assert_eq!(money(5), "$0.05");
    }
}
