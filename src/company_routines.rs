//! The company's own standing jobs are routines like any other: one record, one schedule, one run history, one
//! pause switch. They live in `company/routines.json` and carry a `template` naming the built-in job that runs
//! them (the office duties and the weekly access review), so asking the agent to "stop the morning brief" or
//! "move the access review to Friday" is the same request as for any routine, and the Track work list shows
//! them beside the rest. Nothing in the duties keeps a clock of its own.

use crate::auth::AuthStore;
use crate::{company_db, duties, it_duties, records, routines, scheduler, Config, PeopleState};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The built-in jobs: (template, name, what it does, schedule). A repeat of any of them is harmless, so a
/// slower or faster schedule only changes how soon it notices.
pub const TEMPLATES: [(&str, &str, &str, &str); 4] = [
    ("follow-ups", "Chase unpaid invoices and quiet quotes", "Draft a polite reminder for each overdue invoice and each quote nobody answered, held for a yes. Nothing is sent.", "every 1h"),
    ("brief", "Morning brief", "Put one card on each person's Today list with what is waiting, what got done and what today holds. Never before 6 in the morning.", "every 1h"),
    ("meeting-prep", "Meeting prep", "Before a meeting with an outside guest, one card with what Ergon knows about them.", "every 1h"),
    ("access-review", "Weekly access review", "Look for accounts nobody uses, leavers who still hold keys and stale access keys, and raise one card to the admins.", "every 7d"),
];

pub fn dir(root_data_dir: &Path) -> PathBuf {
    company_db::company_dir(root_data_dir)
}

/// The routine id of a built-in job.
pub fn id(template: &str) -> String {
    format!("tpl-{template}")
}

/// Makes sure each built-in job has its routine. A job that was already running on its old clock keeps its
/// place in the schedule (its routine starts from when that clock last ran it), and one that never ran is due
/// at once, as before. Asking again never undoes a pause or a retime.
pub fn seed(root: &Config, now: u64) {
    let d = dir(&root.data_dir);
    for (template, name, about, schedule) in TEMPLATES {
        let every = scheduler::parse_cadence(schedule).ok().and_then(|c| c.explicit_interval_secs()).unwrap_or(3600);
        let old_clock = if template == "access-review" {
            it_duties::state(root)["duties"]["access_review"]["last_run_ms"].as_u64()
        } else {
            duties::state(root)["last_check_ms"].as_u64()
        };
        let last = old_clock.filter(|t| *t > 0);
        let created = last.unwrap_or(now.saturating_sub(every * 1000));
        let _ = routines::add_template(&d, &id(template), template, name, about, schedule, last, created);
    }
}

/// Runs each company routine that is due, once, and writes the result into the same run history as any other
/// routine. `notify(person, kind, title, body)` is told about each new card so a phone can ping. Returns the
/// routine ids that ran.
pub fn run_due(root: &Config, auth: &AuthStore, people: &RwLock<PeopleState>, now: u64, mut notify: impl FnMut(&str, &str, &str, &str)) -> Vec<String> {
    let d = dir(&root.data_dir);
    // One pass at a time per company folder: a slow follow-up draft must not be started again by the next tick.
    let pass = crate::tools::path_lock(&d.join(".pass"));
    let Ok(_pass) = pass.try_lock() else { return Vec::new() };
    let mut ran = Vec::new();
    for r in scheduler::find_due_routines(&routines::list_routines(&d), now) {
        let (rid, name, template) = (r["id"].as_str().unwrap_or(""), r["name"].as_str().unwrap_or(""), r["template"].as_str().unwrap_or(""));
        let office = duties::Ctx { root, auth, people };
        let did = if template == "access-review" {
            it_duties::run(&it_duties::Ctx { root, auth, people }, now, |p, t, b| notify(p, "it_duty", t, b))
        } else if duties::DUTIES.contains(&template) {
            duties::run(&office, now, template, |p, t, b| notify(p, "duty", t, b))
        } else {
            // Not one of ours: a person's own routine never sits here, and an unknown one is left alone.
            continue;
        };
        let summary = if did.is_empty() { "Nothing needed doing.".to_string() } else { format!("Done: {}.", did.join(", ")) };
        routines::record_run_at(&d, rid, "", "ok", now);
        let _ = scheduler::record_run_history(&d, scheduler::new_run_record(rid, name, now, records::now_millis().max(now), "ok", None, None, &summary, "scheduled", None));
        ran.push(rid.to_string());
    }
    ran
}

/// Whether a built-in job is paused.
pub fn paused(root_data_dir: &Path, template: &str) -> bool {
    routines::get_routine(&dir(root_data_dir), &id(template)).is_some_and(|r: Value| r["enabled"] == false)
}
