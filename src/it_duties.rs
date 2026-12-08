//! The IT desk's standing duties. They run on a schedule with no one asking, read only
//! what Ergon already holds, and speak up only when a person must decide something: one
//! card on the Today list, never a screen of their own. What each duty has really done is
//! kept in `company/it_duties.json` and feeds the honest Covered / Partly / Not covered
//! list in Box Health.
//!
//! - **Access review** (weekly): accounts nobody has used, people who never signed in,
//!   leavers who still hold keys or app sign-ins, access keys that went stale.
//! - **Mail check** (as mail arrives in a connected mailbox): fake or dangerous messages
//!   are held for a yes or no instead of being routed and answered.
//! - **Backups and updates** are watched by the box watch on its own schedule and reach
//!   the same Today list through its alerts.

use crate::auth::{AuthStore, AuthUser};
use crate::records::{self, now_millis};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{phish, Config, PeopleState};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Mutex, RwLock};

const DAY_MS: u64 = 86_400_000;
const UNUSED_ACCOUNT_DAYS: u64 = 90;
const NEVER_SIGNED_IN_DAYS: u64 = 14;
const STALE_KEY_DAYS: u64 = 90;
const REPEAT_QUIET_DAYS: u64 = 7;
const MAX_ADMINS: usize = 3;

static LOCK: Mutex<()> = Mutex::new(());

pub struct Ctx<'a> {
    pub root: &'a Config,
    pub auth: &'a AuthStore,
    pub people: &'a RwLock<PeopleState>,
}

fn path(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("it_duties.json")
}

pub fn state(root: &Config) -> Value {
    std::fs::read_to_string(path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn update_state(root: &Config, f: impl FnOnce(&mut Value)) {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut st = state(root);
    f(&mut st);
    if let Ok(bytes) = serde_json::to_vec_pretty(&st) {
        let _ = atomic_write_bytes_with_mode(&path(root), &bytes, Some(0o600));
    }
}

struct Finding {
    key: String,
    line: String,
}

fn days_since(now: u64, then: u64) -> u64 {
    now.saturating_sub(then) / DAY_MS
}

fn access_findings(ctx: &Ctx, now: u64) -> Vec<Finding> {
    let users = ctx.auth.list_users();
    let keys = crate::auth::list_api_keys(&ctx.root.data_dir);
    let mut out = Vec::new();
    let active: Vec<&AuthUser> = users.iter().filter(|u| !u.disabled).collect();
    for u in &active {
        match u.last_login_ms {
            None if days_since(now, u.created_ms) >= NEVER_SIGNED_IN_DAYS => out.push(Finding {
                key: format!("never:{}", u.id),
                line: format!("{} has an account from {} days ago and has never signed in", u.display_name, days_since(now, u.created_ms)),
            }),
            Some(t) if days_since(now, t) >= UNUSED_ACCOUNT_DAYS => out.push(Finding {
                key: format!("idle:{}", u.id),
                line: format!("{} has not signed in for {} days", u.display_name, days_since(now, t)),
            }),
            _ => {}
        }
    }
    let admins = active.iter().filter(|u| u.role.is_admin()).count();
    if admins > MAX_ADMINS {
        out.push(Finding { key: format!("admins:{admins}"), line: format!("{admins} people are administrators; fewer is safer") });
    }
    for u in users.iter().filter(|u| u.disabled) {
        let held = keys.iter().filter(|k| k.person_id == u.person_id).count();
        let person = ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.iter().find(|p| p.id == u.person_id).cloned();
        let apps = person
            .map(|p| crate::it_desk::connected_providers(&ctx.root.person_config(&p).data_dir).len())
            .unwrap_or(0);
        if held + apps > 0 {
            out.push(Finding {
                key: format!("leftover:{}", u.id),
                line: format!("{}'s account is off but still holds {} access key(s) and {} app sign-in(s)", u.display_name, held, apps),
            });
        }
    }
    for k in &keys {
        let who = users.iter().find(|u| u.person_id == k.person_id).map_or(k.person_id.clone(), |u| u.display_name.clone());
        if k.expires_at_ms.is_some_and(|e| e < now) {
            out.push(Finding { key: format!("expired:{}", k.id), line: format!("The access key \"{}\" ({who}) has expired but is still on the list", k.name) });
        } else if k.last_used_ms.map_or(days_since(now, k.created_ms), |t| days_since(now, t)) >= STALE_KEY_DAYS {
            out.push(Finding { key: format!("stale:{}", k.id), line: format!("The access key \"{}\" ({who}) has not been used for {} days", k.name, STALE_KEY_DAYS) });
        }
    }
    out
}

/// Every active administrator's own data folder, where their Today list lives.
pub(crate) fn admin_dirs(ctx: &Ctx) -> Vec<(String, PathBuf)> {
    let people = ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.clone();
    ctx.auth
        .list_users()
        .into_iter()
        .filter(|u| u.role.is_admin() && !u.disabled)
        .filter_map(|u| people.iter().find(|p| p.id == u.person_id).map(|p| (p.id.clone(), ctx.root.person_config(p).data_dir)))
        .collect()
}

pub(crate) fn post_finding(dir: &std::path::Path, title: &str, summary: &str, lines: &[String], fingerprint: &str) -> String {
    let steps: Vec<Value> = lines.iter().enumerate().map(|(i, l)| json!({"id": format!("f{i}"), "text": l, "later": false})).collect();
    records::add_decision_with(
        dir,
        "it_finding",
        summary,
        None,
        "",
        json!({"title": title, "steps": steps, "yes": "Got it", "no": "Remind me later", "fingerprint": fingerprint}),
    )
}

/// Posts a finding card, unless the same findings are already waiting, were acknowledged, or were put off within the last week.
/// `on_new` is told the summary of a card that was posted, so the admin's phone can ping.
pub(crate) fn raise_finding(dir: &std::path::Path, title: &str, summary: &str, lines: &[String], fingerprint: &str, now: u64, on_new: impl FnOnce(&str)) {
    let already = records::load_decisions(dir).iter().any(|d| {
        d["kind"] == "it_finding"
            && d["fingerprint"] == fingerprint
            && match d["status"].as_str() {
                Some("denied") => now.saturating_sub(d["resolved_ts"].as_u64().unwrap_or(0)) < REPEAT_QUIET_DAYS * DAY_MS,
                _ => true,
            }
    });
    if !already {
        post_finding(dir, title, summary, lines, fingerprint);
        on_new(summary);
    }
}

/// The IT desk's PC patching (`pc_inventory`): starts due patch jobs, tells admins how they went and offers updates
/// for PCs that are behind. It runs on every watch tick because it dispatches jobs and judges fresh PC reports; it is
/// the box's own plumbing, not work a person would schedule, so it is not a routine.
pub fn run_pcs(ctx: &Ctx, now: u64, mut notify: impl FnMut(&str, &str, &str)) {
    crate::pc_inventory::duty(ctx, now, &mut notify);
}

/// The weekly access review. When it runs is its routine's schedule (`company_routines.rs`), not a clock in here;
/// the same findings never come back as a second card, so a repeat is harmless. Returns what ran, so the caller
/// can say what happened. `notify` is told about each new card so the admin's phone can ping.
pub fn run(ctx: &Ctx, now: u64, mut notify: impl FnMut(&str, &str, &str)) -> Vec<&'static str> {
    let mut ran = Vec::new();
    if !ctx.auth.has_users() {
        return ran;
    }
    let findings = access_findings(ctx, now);
    let mut keys: Vec<String> = findings.iter().map(|f| f.key.clone()).collect();
    keys.sort();
    let fingerprint = keys.join("|");
    if !findings.is_empty() {
        let lines: Vec<String> = findings.iter().map(|f| f.line.clone()).collect();
        let summary = format!("Access review: {} thing{} to look at", lines.len(), if lines.len() == 1 { "" } else { "s" });
        for (pid, dir) in admin_dirs(ctx) {
            raise_finding(&dir, "Worth a look: who has access", &summary, &lines, &fingerprint, now, |_| notify(&pid, &summary, &lines.join(". ")));
        }
    }
    update_state(ctx.root, |st| {
        let d = &mut st["duties"]["access_review"];
        d["last_run_ms"] = json!(now);
        d["findings"] = json!(findings.len());
        d["accounts_checked"] = json!(ctx.auth.list_users().len());
    });
    ran.push("access_review");
    ran
}

// ---------------------------------------------------------------------------
// Mail check
// ---------------------------------------------------------------------------

/// What the mail check knows about the company: its domains and its people.
pub fn known_for_mail(root: &Config, account: &str) -> phish::Known {
    let dir = crate::desk::mail::directory(root);
    let mut k = phish::Known::default();
    for e in &dir {
        let (name, email) = (e["name"].as_str().unwrap_or(""), e["email"].as_str().unwrap_or(""));
        let d = phish::domain_of(email);
        if !d.is_empty() && !k.domains.contains(&d) {
            k.domains.push(d);
        }
        k.people.push((name.to_string(), email.to_string()));
    }
    let own = phish::domain_of(account);
    if !own.is_empty() && !k.domains.contains(&own) {
        k.domains.push(own);
    }
    k
}

/// Looks at one incoming message. A suspicious one is held: the recipient gets one card
/// and nothing is routed, drafted or answered until they say it is fine.
/// Returns the verdict reasons when held.
pub fn screen_mail(root: &Config, recipient_dir: &std::path::Path, msg: &phish::Msg, mail: &crate::desk::Mail) -> Option<Vec<String>> {
    let verdict = phish::assess(msg, &known_for_mail(root, &mail.to));
    let held = verdict.score >= phish::HOLD_AT;
    update_state(root, |st| {
        let m = &mut st["mail_check"];
        m["checked"] = json!(m["checked"].as_u64().unwrap_or(0) + 1);
        m["last_ms"] = json!(now_millis());
        if held {
            m["held"] = json!(m["held"].as_u64().unwrap_or(0) + 1);
        }
    });
    if !held {
        return None;
    }
    let steps: Vec<Value> = verdict.reasons.iter().enumerate().map(|(i, l)| json!({"id": format!("r{i}"), "text": l, "later": false})).collect();
    records::add_decision_with(
        recipient_dir,
        "phish_hold",
        &format!("This email from {} looks fake: \"{}\"", mail.from, crate::truncate(&mail.subject, 80)),
        None,
        "",
        json!({
            "title": "Hold this email?",
            "steps": steps,
            "yes": "Keep it held",
            "no": "It's fine, use it",
            "mail": {"from": mail.from, "to": mail.to, "subject": mail.subject, "body": crate::truncate(&mail.body, 20_000)},
        }),
    );
    Some(verdict.reasons)
}

/// The yes or no on a held message, or an acknowledged finding. `None` for other decisions.
pub fn settle(root: &Config, decision: &Value, approve: bool) -> Option<String> {
    match decision["kind"].as_str()? {
        "it_finding" => Some(if approve { "Noted." } else { "Okay, Ergon will bring it up again next week." }.to_string()),
        "phish_hold" if approve => Some("Held. Nothing was opened, forwarded or answered.".to_string()),
        "phish_hold" => {
            let m = &decision["mail"];
            let mail = crate::desk::Mail {
                from: m["from"].as_str().unwrap_or("").into(),
                to: m["to"].as_str().unwrap_or("").into(),
                subject: m["subject"].as_str().unwrap_or("").into(),
                body: m["body"].as_str().unwrap_or("").into(),
            };
            Some(match crate::desk::inbound(root, &mail) {
                Ok(_) => "You said it is fine, so it was sent on to whoever handles it. Nothing was answered.".to_string(),
                Err(e) => format!("You said it is fine, but it could not be routed: {e}"),
            })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Coverage
// ---------------------------------------------------------------------------

/// What Box Health says about three IT areas, from what the duties have really done.
pub fn coverage(data_dir: &std::path::Path, now: u64) -> [(&'static str, &'static str, String); 3] {
    let root = &Config { data_dir: data_dir.to_path_buf(), workspace_dir: data_dir.join("workspace"), memory_path: data_dir.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let st = state(root);
    let inbox_on = crate::desk::inbox::status(root)["enabled"] == true;
    let m = &st["mail_check"];
    let checked_recently = m["last_ms"].as_u64().is_some_and(|t| now.saturating_sub(t) < 7 * DAY_MS);
    let mail = if inbox_on && checked_recently {
        ("Email and phishing safety", "partly", format!(
            "Mail arriving in connected Outlook mailboxes is checked against fake-sender, lookalike-domain, mismatched-link and payment-pressure rules: {} checked, {} held for a yes or no. Rules can miss a clever fake. Other mailboxes, and mail that never reaches Ergon, are not checked.",
            m["checked"].as_u64().unwrap_or(0), m["held"].as_u64().unwrap_or(0)))
    } else if inbox_on {
        ("Email and phishing safety", "partly", "The mail check is on and waiting for new mail in connected Outlook mailboxes. Other mailboxes are not checked.".to_string())
    } else {
        ("Email and phishing safety", "not_covered", "Turn on Email routing for the Microsoft 365 connection and Ergon starts checking each new message in connected mailboxes for fakes.".to_string())
    };
    let a = &st["duties"]["access_review"];
    let access = match a["last_run_ms"].as_u64() {
        _ if crate::company_routines::paused(data_dir, "access-review") => ("Accounts and access", "partly", "Admins add people, reset passwords and turn accounts off, and joiner and leaver changes need one approval. The weekly access review is paused, so nothing is looking at accounts and keys until it is turned back on (ask your agent). Ergon cannot see accounts inside Microsoft, Google or other apps.".to_string()),
        Some(t) => ("Accounts and access", "partly", format!(
            "Admins add people, reset passwords and turn accounts off, and joiner and leaver changes need one approval. Every week Ergon reviews its own accounts and keys (last run {} days ago, {} thing(s) found). It cannot see accounts inside Microsoft, Google or other apps.",
            days_since(now, t), a["findings"].as_u64().unwrap_or(0))),
        None => ("Accounts and access", "partly", "Admins add people, reset passwords and turn accounts off, and joiner and leaver changes need one approval. The weekly access review has not run yet. Ergon cannot see accounts inside Microsoft, Google or other apps.".to_string()),
    };
    [access, mail, crate::pc_inventory::coverage(data_dir, now)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coverage_is_not_covered_until_mail_checking_is_on() {
        let root = std::env::temp_dir().join(format!("ergon-duties-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("w"), memory_path: root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        let [access, mail, pcs] = coverage(&cfg.data_dir, now_millis());
        assert_eq!(pcs.1, "partly");
        assert_eq!(access.1, "partly");
        assert_eq!(mail.1, "not_covered");
    }
}
