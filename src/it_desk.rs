//! The IT desk's people, data and PC changes: joiner, leaver, restore, the data-governance three (export one
//! person's data, erase it for good, set how long chat, mail copies or files are kept), and patch (install the updates
//! waiting on company PCs).
//!
//! An administrator's agent asks for a change. Ergon freezes a
//! plain checklist of exactly what will happen and parks it as one approval. Approving runs
//! those same steps in code with no model involved; the checklist is recomputed at that
//! moment and the change is refused if it no longer matches what was shown. Every outcome is
//! written to `company/it_changes.json`, which doubles as the audit trail and holds what is
//! needed to bring a leaver back within their window.

use crate::auth::{AuthStore, AuthUser, Role};
use crate::desk::mail;
use crate::library::{self, Library};
use crate::erasure::{self, Who};
use crate::retention::{self, Kind};
use crate::records::{self, now_millis};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{backup, plugin_cloud, secret_store, Config, PeopleState, Person};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// The decision kind these approvals use.
pub const KIND: &str = "it_change";
const DAY_MS: u64 = 86_400_000;
const DEFAULT_WINDOW_DAYS: u64 = 30;
const MAX_WINDOW_DAYS: u64 = 90;
const MIN_RETENTION_DAYS: u64 = 7;
const MAX_RETENTION_DAYS: u64 = 3650;
const MAX_COPY_FILES: usize = 5_000;
const MAX_COPY_BYTES: u64 = 512 * 1024 * 1024;
const PROVIDERS: [&str; 2] = ["microsoft", "google"];
/// Vault entries a person can hold: outside logins, app keys, cloud sign-ins, a personal AI key.
const VAULT_PREFIXES: [&str; 4] = ["connector:", "plugin:", "plugin_oauth:", "person_model:"];

pub struct Ctx<'a> {
    pub root: &'a Config,
    pub auth: &'a AuthStore,
    pub people: &'a RwLock<PeopleState>,
    pub library: &'a Library,
    /// The box's own updater, where there is one (approving an update needs it; asking does not).
    pub updater: Option<std::sync::Arc<crate::update::Updater>>,
    /// Says something in the chat where this was asked, for work that finishes later. None when it was not asked in a chat.
    pub tell: Option<std::sync::Arc<dyn Fn(String) + Send + Sync>>,
}

struct Step {
    id: &'static str,
    text: String,
    /// Waiting on a person or another system; Ergon does nothing for it now.
    later: bool,
}

struct Plan {
    title: String,
    summary: String,
    yes: String,
    hold: bool,
    steps: Vec<Step>,
}

impl Plan {
    fn steps_json(&self) -> Value {
        Value::Array(self.steps.iter().map(|s| json!({"id": s.id, "text": s.text, "later": s.later})).collect())
    }
}

pub fn role_label(role: Role) -> &'static str {
    match role {
        Role::Admin => "AI & IT Lead",
        Role::Pm => "Project manager",
        Role::Ae => "Account executive",
        Role::Office => "Office and billing",
        Role::Installer => "Installer",
        Role::Member => "Team member",
    }
}

/// What a new person's agent starts with, by role. Every id is in the baseline library.
pub fn starter_set(role: Role) -> &'static [&'static str] {
    match role {
        Role::Admin => &[
            "it-onboarder", "access-reviewer", "help-desk", "mail-security-reviewer", "onboard-employee",
            "offboard-employee", "review-access", "check-backups-and-updates", "triage-help-request",
            "review-suspicious-email",
        ],
        Role::Pm => &["inbox-triager", "reply-drafter", "scheduler", "meeting-briefer", "triage-inbox", "find-meeting-time", "meeting-brief"],
        Role::Ae => &[
            "inbox-triager", "reply-drafter", "scheduler", "meeting-briefer", "estimator", "triage-inbox", "draft-reply",
            "find-meeting-time", "meeting-brief",
        ],
        Role::Office => &["inbox-triager", "reply-drafter", "collections-clerk", "invoice-follow-ups", "triage-inbox", "draft-reply", "chase-unpaid-invoices"],
        Role::Installer => &["scheduler", "find-meeting-time"],
        Role::Member => &["inbox-triager", "reply-drafter", "triage-inbox", "draft-reply"],
    }
}

fn first_name(name: &str) -> &str {
    name.split_whitespace().next().unwrap_or(name)
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").trim().to_string()
}

fn flat(raw: &str, cap: usize) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(cap).collect()
}

fn date(ms: u64) -> String {
    records::date_string_local(ms)
}

fn person_by_id(ctx: &Ctx, id: &str) -> Option<Person> {
    ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.iter().find(|p| p.id == id).cloned()
}

fn person_of(ctx: &Ctx, user: &AuthUser) -> Result<Person, String> {
    person_by_id(ctx, &user.person_id).ok_or_else(|| format!("{} has no workspace on this box", user.display_name))
}

/// A person's own folder, for the changes that copy or delete all of it. The first account of an install
/// without sign-in keeps its data in the company's own folder, so it cannot be split out.
fn own_folder(ctx: &Ctx, user: &AuthUser) -> Result<(Person, Config), String> {
    let person = person_of(ctx, user)?;
    if person.id == "default" {
        return Err(format!("{}'s files sit in the company's own folder, so they cannot be handled on their own", user.display_name));
    }
    let cfg = ctx.root.person_config(&person);
    Ok((person, cfg))
}

/// Whether a mail directory entry is this person's.
fn is_entry_of(e: &Value, user: &AuthUser) -> bool {
    entry_of(e, &user.person_id, user.email.as_deref())
}

fn entry_of(e: &Value, person_id: &str, email: Option<&str>) -> bool {
    e["id"] == person_id || e["email"].as_str().is_some_and(|m| email == Some(&m.to_ascii_lowercase()))
}

fn find_user(ctx: &Ctx, who: &str) -> Result<AuthUser, String> {
    let w = who.trim().to_ascii_lowercase();
    if w.is_empty() {
        return Err("say who".to_string());
    }
    let users = ctx.auth.list_users();
    let mut hits: Vec<AuthUser> = users
        .iter()
        .filter(|u| u.id == who.trim() || u.person_id.to_ascii_lowercase() == w || u.username == w || u.email.as_deref() == Some(w.as_str()) || u.display_name.to_ascii_lowercase() == w)
        .cloned()
        .collect();
    if hits.is_empty() {
        // "Sam" is enough when only one Sam has an account here.
        hits = users.into_iter().filter(|u| first_name(&u.display_name).eq_ignore_ascii_case(&w)).collect();
    }
    match hits.len() {
        1 => Ok(hits[0].clone()),
        0 => Err(format!("no one called '{}' has an account here: use their email address or full name", who.trim())),
        _ => Err(format!("more than one person matches '{}': use their email", who.trim())),
    }
}

fn people_files(dir: &Path) -> (usize, u64) {
    fn walk(dir: &Path, files: &mut usize, bytes: &mut u64) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            if m.is_dir() {
                walk(&e.path(), files, bytes);
            } else if m.is_file() {
                *files += 1;
                *bytes += m.len();
            }
        }
    }
    let (mut files, mut bytes) = (0, 0);
    walk(dir, &mut files, &mut bytes);
    (files, bytes)
}

fn copy_tree(from: &Path, to: &Path) -> Result<usize, String> {
    let mut n = 0;
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
        let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
        let target = to.join(e.file_name());
        if m.is_dir() {
            n += copy_tree(&e.path(), &target)?;
        } else if m.is_file() {
            std::fs::copy(e.path(), &target).map_err(|e| e.to_string())?;
            n += 1;
        }
    }
    Ok(n)
}

pub(crate) fn connected_providers(person_dir: &Path) -> Vec<&'static str> {
    PROVIDERS.iter().copied().filter(|p| plugin_cloud::connected_account_label(person_dir, p).is_some()).collect()
}

fn provider_name(p: &str) -> &'static str {
    plugin_cloud::suite_label(p)
}

/// Saved outside logins (mail servers, app keys) other than the cloud sign-ins and the AI key.
fn other_logins(person_dir: &Path) -> usize {
    ["connector:", "plugin:"].iter().map(|p| secret_store::load_prefix_secrets(person_dir, p).map(|m| m.len()).unwrap_or(0)).sum()
}

// ---------------------------------------------------------------------------
// The change log (audit trail)
// ---------------------------------------------------------------------------

fn log_path(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("it_changes.json")
}

pub fn changes(root: &Config) -> Vec<Value> {
    std::fs::read_to_string(log_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["changes"].as_array().cloned())
        .unwrap_or_default()
}

fn save_changes(root: &Config, items: &[Value]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&json!({"changes": items})).map_err(|e| e.to_string())?;
    atomic_write_bytes_with_mode(&log_path(root), &bytes, Some(0o600)).map_err(|e| e.to_string())
}

fn record(root: &Config, entry: Value) -> Result<(), String> {
    lock_file!(log_path(root));
    let mut items = changes(root);
    items.push(entry);
    save_changes(root, &items)
}

fn update_record(root: &Config, id: &str, f: impl FnOnce(&mut Value)) {
    lock_file!(log_path(root));
    let mut items = changes(root);
    if let Some(e) = items.iter_mut().find(|e| e["id"] == id) {
        f(e);
        let _ = save_changes(root, &items);
    }
}

/// The leaver change that can still be brought back for this account, newest first.
fn open_leaver(root: &Config, user_id: &str) -> Option<Value> {
    changes(root).into_iter().rev().find(|c| c["kind"] == "leaver" && c["user_id"] == user_id && c["state"] != "restored" && c["state"] != "denied")
}

/// Earlier records keep what was needed to bring a leaver back (name, mail entry); erasing the person clears it.
fn scrub_snapshots(root: &Config, user_id: &str) {
    lock_file!(log_path(root));
    let mut items = changes(root);
    for e in items.iter_mut().filter(|e| e["user_id"] == user_id) {
        e["snapshot"] = json!({});
    }
    let _ = save_changes(root, &items);
}

// ---------------------------------------------------------------------------
// Asking
// ---------------------------------------------------------------------------

/// Turns what an agent asked for into a payload that names exact people, or says why not.
fn canonical(ctx: &Ctx, requester: &str, input: &Value) -> Result<Value, String> {
    match input["kind"].as_str().unwrap_or("").trim() {
        "joiner" => {
            let name = flat(&text(input, "name"), 80);
            let email = text(input, "email").to_ascii_lowercase();
            if name.is_empty() {
                return Err("a new person needs a name".to_string());
            }
            if !email.contains('@') || email.contains(char::is_whitespace) || crate::auth::normalize_username(&email).is_err() {
                return Err(format!("'{email}' is not a usable email address"));
            }
            let role = Role::parse_strict(&text(input, "role")).unwrap_or(Role::Member);
            Ok(json!({"kind": "joiner", "name": name, "email": email, "role": role.as_str(), "requested_by": requester}))
        }
        "leaver" => {
            let user = find_user(ctx, &text(input, "user"))?;
            let successor = find_user(ctx, &text(input, "successor")).map_err(|e| format!("who takes over: {e}"))?;
            let days = input["window_days"].as_u64().unwrap_or(DEFAULT_WINDOW_DAYS).clamp(1, MAX_WINDOW_DAYS);
            Ok(json!({"kind": "leaver", "user_id": user.id, "successor_id": successor.id, "window_days": days, "requested_by": requester}))
        }
        "restore" => {
            let user = find_user(ctx, &text(input, "user"))?;
            Ok(json!({"kind": "restore", "user_id": user.id, "requested_by": requester}))
        }
        kind @ ("export" | "erase") => {
            let user = find_user(ctx, &text(input, "user"))?;
            Ok(json!({"kind": kind, "user_id": user.id, "requested_by": requester}))
        }
        "retention" => {
            let of = Kind::parse(&text(input, "of")).ok_or("retention covers chat, mail or files: say which with \"of\"")?;
            let days = input["days"].as_u64().ok_or_else(|| format!("retention needs days: how many days of {} to keep, or 0 to keep everything", of.word()))?;
            if days != 0 && days < MIN_RETENTION_DAYS {
                return Err(format!("{} must be kept at least {MIN_RETENTION_DAYS} days (or 0 to keep everything)", of.word()));
            }
            Ok(json!({"kind": "retention", "of": of.word(), "days": days.min(MAX_RETENTION_DAYS), "requested_by": requester}))
        }
        "provider" => {
            let url = ctx.root.model_base_url.trim().to_string();
            if url.is_empty() || crate::is_loopback_url(&url) {
                return Err("Ergon is not sending work to an outside AI service, so there is nothing to confirm".to_string());
            }
            Ok(json!({"kind": "provider", "url": url, "requested_by": requester}))
        }
        "patch" => {
            if !input["pause"].is_null() || !input["go"].is_null() || !input["pilots"].is_null() {
                return Err("use kind 'rings' (not 'patch') to pause PC updates, set pilots, or go ahead with a stopped Ergon version".to_string());
            }
            let people: Vec<(String, String)> = ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.iter().map(|p| (p.id.clone(), p.name.clone())).collect();
            let pcs = crate::pc_inventory::resolve(&ctx.root.data_dir, &text(input, "pc"), &people)?;
            let when = if text(input, "when") == "now" { "now" } else { "tonight" };
            Ok(json!({"kind": "patch", "pcs": pcs, "when": when, "requested_by": requester}))
        }
        "sign_in" => crate::company_sign_in::canonical(requester, input),
        "update" => {
            if !input["pause"].is_null() || !input["go"].is_null() || !input["pilots"].is_null() || !input["pc"].is_null() {
                return Err("use kind 'rings' (not 'update') to set pilots, pause PC updates, or go ahead with a stopped Ergon version on PCs".to_string());
            }
            Ok(json!({"kind": "update", "requested_by": requester}))
        }
        "restore_backup" => {
            let want = flat(&text(input, "backup"), 120).to_ascii_lowercase();
            let undo = ["undo", "safety", "pre-restore"].iter().any(|w| want.contains(w));
            let all = restorable(ctx.root, if undo { "pre_restore" } else { "backup" });
            let seconds = |all: &[backup::BackupListEntry]| all.iter().take(10).map(|b| format!("{} UTC", stamp(b))).collect::<Vec<_>>().join("; ");
            if want == "list" {
                return Err(if all.is_empty() { "there are no backups on this server yet".to_string() } else { format!("nothing was filed. The backups on this server, newest first: {}. Ask again with \"latest\", a date, or a date and time from this list", seconds(&all)) });
            }
            let by_name = |b: &&backup::BackupListEntry| b.name.to_ascii_lowercase() == want || b.name.to_ascii_lowercase() == format!("{want}.zip");
            let newest = want.is_empty() || ["latest", "newest", "last", "recent", "undo", "safety"].iter().any(|w| want.contains(w));
            let chosen = if newest {
                all.first()
            } else {
                let at = want.trim_end_matches("utc").trim().replace('t', " ");
                all.iter()
                    .find(by_name)
                    .or_else(|| all.iter().find(|b| backup_day(&b.name).as_deref() == Some(want.as_str())))
                    .or_else(|| all.iter().find(|b| want.contains(':') && stamp(b).contains(&at)))
            };
            let Some(b) = chosen else {
                return Err(if undo {
                    "there is no safety copy to go back to: no restore has been done on this server".to_string()
                } else if all.is_empty() {
                    "there are no backups on this server yet".to_string()
                } else {
                    format!("there is no backup from {want}. The newest are: {}. Ask for \"latest\" or give a date, or a date and time, from this list", seconds(&all))
                });
            };
            Ok(json!({"kind": "restore_backup", "backup": b.name, "requested_by": requester}))
        }
        "rings" => crate::update_rings::canonical(&ctx.root.data_dir, requester, input),
        other => Err(format!("kind must be joiner, leaver, restore, restore_backup, export, erase, retention, provider, patch, update, rings or sign_in, not '{other}'")),
    }
}

fn plan(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    // One PC with no accounts has one person at it, who is its administrator; only changes to people need accounts.
    if !ctx.auth.has_users() && p["kind"].as_str() != Some("update") {
        return Err("sign-in is not turned on yet: create the first administrator account before managing people".to_string());
    }
    match p["kind"].as_str().unwrap_or("") {
        "joiner" => plan_joiner(ctx, p),
        "leaver" => plan_leaver(ctx, p),
        "restore" => plan_restore(ctx, p),
        "export" => plan_export(ctx, p),
        "erase" => plan_erase(ctx, p),
        "retention" => plan_retention(ctx, p),
        "patch" => patch_plan(ctx.root, p),
        "provider" => plan_provider(ctx, p),
        "sign_in" => {
            let s = crate::company_sign_in::plan(ctx.auth, p)?;
            let steps = s.lines.into_iter().map(|(id, text, later)| Step { id, text, later }).collect();
            Ok(Plan { title: "Turn on company sign-in?".to_string(), summary: s.summary, yes: s.yes, hold: false, steps })
        }
        "update" => plan_update(ctx),
        "restore_backup" => plan_restore_backup(ctx, p),
        "rings" => {
            let s = crate::update_rings::plan(&ctx.root.data_dir, p)?;
            let steps = s.lines.into_iter().map(|(id, text, later)| Step { id, text, later }).collect();
            Ok(Plan { title: format!("{}?", s.summary), summary: s.summary, yes: s.yes, hold: false, steps })
        }
        _ => Err("unknown change".to_string()),
    }
}

fn plan_joiner(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let (name, email) = (text(p, "name"), text(p, "email"));
    let role = Role::parse_strict(&text(p, "role")).unwrap_or(Role::Member);
    if ctx.auth.list_users().iter().any(|u| u.email.as_deref() == Some(email.as_str()) || u.username == email) {
        return Err(format!("{email} already has an account"));
    }
    let first = first_name(&name).to_string();
    let items: Vec<String> = starter_set(role).iter().filter_map(|id| ctx.library.get(id)).map(|i| i.name).collect();
    let mut steps = vec![
        Step { id: "account", text: format!("Create {name}'s account ({email}) as {}", role_label(role).to_lowercase()), later: false },
        Step { id: "suite", text: format!("Give {first}'s agent its starter set: {}", items.join(", ")), later: false },
        Step { id: "directory", text: format!("Add {name} to the company mail directory so mail can find them"), later: false },
    ];
    steps.push(Step {
        id: "first_signin",
        text: if ctx.auth.oidc_enabled() {
            format!("{first} signs in the first time with the company sign-in")
        } else {
            format!("You set {first}'s first password under People; until then no one can sign in as {first}")
        },
        later: true,
    });
    let configured: Vec<&str> = PROVIDERS.iter().copied().filter(|p| plugin_cloud::is_provider_configured(&ctx.root.data_dir, p)).collect();
    if !configured.is_empty() {
        let apps: Vec<&str> = configured.iter().map(|p| provider_name(p)).collect();
        steps.push(Step { id: "connect_apps", text: format!("{first} signs in to {} from Connections; Ergon cannot do that for them", apps.join(" and ")), later: true });
    }
    steps.push(Step { id: "ai_key", text: format!("Until you add a personal AI key under Model keys, {first} uses the company key"), later: true });
    Ok(Plan {
        title: "Set up a new person?".to_string(),
        summary: format!("Set up {name} ({})", role_label(role).to_lowercase()),
        yes: "Set them up".to_string(),
        hold: false,
        steps,
    })
}

fn plan_leaver(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let succ = find_user(ctx, &text(p, "successor_id"))?;
    let days = p["window_days"].as_u64().unwrap_or(DEFAULT_WINDOW_DAYS);
    if user.id == succ.id {
        return Err("a person cannot hand their work to themselves".to_string());
    }
    if succ.disabled {
        return Err(format!("{} is turned off, so cannot take over", succ.display_name));
    }
    if user.person_id == text(p, "requested_by") {
        return Err("you cannot turn off your own account: ask another administrator".to_string());
    }
    if user.disabled && open_leaver(ctx.root, &user.id).is_some_and(|c| c["state"] == "done") {
        return Err(format!("{} has already been shut down", user.display_name));
    }
    if user.role.is_admin() && !user.disabled && ctx.auth.list_users().iter().filter(|u| u.role.is_admin() && !u.disabled).count() <= 1 {
        return Err("this is the last active administrator: make someone else an administrator first".to_string());
    }
    let (name, sname) = (user.display_name.clone(), succ.display_name.clone());
    let dir = ctx.root.person_config(&person_of(ctx, &user)?);
    let until = date(now_millis() + days * DAY_MS);
    let mut steps = vec![Step {
        id: "disable",
        text: format!("Turn off {name}'s sign-in and end every session they have open. Can be turned back on until {until}"),
        later: false,
    }];
    if crate::tailnet::configured() {
        steps.push(Step { id: "network", text: format!("Take {name}'s computers and phones off the company network. If you bring them back, their devices are set up again"), later: false });
    }
    let keys = crate::auth::list_api_keys(&ctx.root.data_dir).into_iter().filter(|k| k.person_id == user.person_id).count();
    let ai_key = crate::load_person_model_override(&dir.data_dir).is_some_and(|o| o.api_key.is_some());
    let mut gone = Vec::new();
    if keys > 0 {
        gone.push(format!("{keys} access key{}", if keys == 1 { "" } else { "s" }));
    }
    if ai_key {
        gone.push("their personal AI key".to_string());
    }
    if !gone.is_empty() {
        steps.push(Step { id: "keys", text: format!("Cancel {}. These cannot be brought back; new ones can be issued", gone.join(" and ")), later: false });
    }
    let apps = connected_providers(&dir.data_dir);
    let logins = other_logins(&dir.data_dir) > 0;
    if !apps.is_empty() || logins {
        let mut what: Vec<String> = apps.iter().map(|p| format!("{} sign-in", provider_name(p))).collect();
        if logins {
            what.push("other saved logins".to_string());
        }
        steps.push(Step { id: "logins", text: format!("Delete the {} Ergon holds for {name}. If you bring them back they sign in again", what.join(" and ")), later: false });
    }
    let (files, _) = people_files(&dir.workspace_dir);
    if files > 0 {
        steps.push(Step { id: "files", text: format!("Copy {name}'s {files} file{} to {sname} in a folder called \"From {name}\". The originals stay", if files == 1 { "" } else { "s" }), later: false });
    }
    let in_dir = mail::directory(ctx.root).iter().any(|e| is_entry_of(e, &user));
    if in_dir {
        steps.push(Step { id: "mail", text: format!("{sname} takes over {name}'s mail: their duties and earlier messages go to {sname}, and {name} leaves the mail directory"), later: false });
    }
    steps.push(Step {
        id: "outside",
        text: format!("Remove {name} from Microsoft, Google and any app Ergon does not run. Ergon cannot do that for you"),
        later: true,
    });
    let waiting = records::load_decisions(&dir.data_dir).iter().filter(|d| d["status"] == "pending").count();
    if waiting > 0 {
        steps.push(Step { id: "waiting", text: format!("{waiting} request{} still waiting for {name} stay in their own list, since they act on {name}'s files", if waiting == 1 { "" } else { "s" }), later: true });
    }
    Ok(Plan {
        title: "Turn off a leaver's access?".to_string(),
        summary: format!("{name} is leaving. {sname} takes over their work"),
        yes: "Turn off access".to_string(),
        hold: true,
        steps,
    })
}

fn plan_restore(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let rec = open_leaver(ctx.root, &user.id).ok_or_else(|| format!("{} was not shut down by Ergon, so there is nothing to bring back", user.display_name))?;
    if now_millis() > rec["undo_until_ms"].as_u64().unwrap_or(0) {
        return Err(format!("the window to bring {} back ended on {}", user.display_name, date(rec["undo_until_ms"].as_u64().unwrap_or(0))));
    }
    let name = user.display_name;
    let sname = text(&rec["snapshot"], "successor_name");
    let mut steps = vec![Step { id: "enable", text: format!("Turn {name}'s sign-in back on"), later: false }];
    if rec["snapshot"]["directory_entry"].is_object() {
        steps.push(Step { id: "mail", text: format!("Put {name} back in the mail directory and take their duties and messages back from {sname}"), later: false });
    }
    steps.push(Step { id: "gone", text: format!("Their sessions, access keys, AI key and app sign-ins stay deleted: {name} signs in again and you issue new keys. Files already copied to {sname} stay there"), later: true });
    Ok(Plan {
        title: "Bring a leaver back?".to_string(),
        summary: format!("Bring {name} back"),
        yes: "Bring them back".to_string(),
        hold: false,
        steps,
    })
}

/// What a step Ergon does not do is called: something the person must do, or something left as it is.
pub fn later_label(id: &str) -> &'static str {
    if matches!(id, "outside" | "connect_apps" | "ai_key" | "first_signin" | "waiting") { "Still to do" } else { "Left as it is" }
}

/// "2 years" for whole years, else "90 days".
fn span(days: u64) -> String {
    if days >= 365 && days % 365 == 0 { format!("{} year{}", days / 365, if days == 365 { "" } else { "s" }) } else { format!("{days} days") }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Older backups still hold what a change deletes; Ergon cannot reach into them, so the checklist says so.
fn backups_step(ctx: &Ctx, what: &str) -> Option<Step> {
    let dir = backup::load_backup_config(&ctx.root.data_dir).effective_local_dir(&ctx.root.data_dir);
    (!backup::list_backups(&dir).is_empty()).then(|| Step { id: "backups", text: format!("Backups taken before today still hold {what} until they age out of the backup schedule"), later: true })
}

fn plan_export(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let (_, cfg) = own_folder(ctx, &user)?;
    let (files, _) = people_files(&cfg.data_dir);
    let name = user.display_name;
    Ok(Plan {
        title: "Export one person's data?".to_string(),
        summary: format!("Export everything Ergon holds for {name}"),
        yes: "Make the export".to_string(),
        hold: false,
        steps: vec![
            Step { id: "zip", text: format!("Put a zip of {name}'s {files} file{} in your own files, in a folder called \"Data exports\". It holds their files, chats, memory, requests and settings. Saved logins and AI keys are left out", plural(files)), later: false },
            Step { id: "shared", text: format!("Anything {name} added to shared company records or notes, and mail already sent on to colleagues, is not in it"), later: true },
        ],
    })
}

/// Where backups of this box sit: the local folder, a folder copy offsite, and the one pre-restore snapshots go to.
fn backup_dirs(root: &Config) -> Vec<PathBuf> {
    let cfg = backup::load_backup_config(&root.data_dir);
    let mut dirs = vec![cfg.effective_local_dir(&root.data_dir), root.data_dir.join("backups")];
    if let Some(f) = Some(&cfg.offsite).filter(|o| o.kind == "folder").and_then(|o| o.folder_path.as_deref()).map(str::trim).filter(|f| !f.is_empty()) {
        dirs.push(PathBuf::from(f));
    }
    dirs.dedup();
    dirs
}

/// How many backups still hold this person's folder.
fn backups_holding(root: &Config, person_id: &str) -> usize {
    backup_dirs(root).iter().map(|d| backup::backups_holding(d, &format!("people/{person_id}/")).len()).sum()
}

/// The start of the name every export of this person's data carries.
pub(crate) fn export_prefix(name: &str) -> String {
    format!("{} data ", flat(name, 60).replace(['/', '\\'], "-"))
}

/// Exports made of this person, in whichever administrator's files they landed.
fn exports_of(ctx: &Ctx, name: &str) -> Vec<PathBuf> {
    let prefix = export_prefix(name);
    let people = ctx.people.read().unwrap_or_else(|p| p.into_inner()).people.clone();
    let named = |f: &PathBuf| f.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".zip"));
    people.iter().flat_map(|p| std::fs::read_dir(ctx.root.person_config(p).workspace_dir.join("Data exports")).into_iter().flatten().flatten().map(|e| e.path()).filter(named).collect::<Vec<_>>()).collect()
}

fn plan_erase(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let name = user.display_name.clone();
    if !user.disabled {
        return Err(format!("{name} can still sign in, so nothing is erased. Ask your person whether {name} has left and who takes over their work: only on their yes does a leaver change come first, then the erase"));
    }
    let (person, cfg) = own_folder(ctx, &user)?;
    let (files, _) = people_files(&cfg.data_dir);
    let window = open_leaver(ctx.root, &user.id).filter(|c| now_millis() <= c["undo_until_ms"].as_u64().unwrap_or(0));
    let ends = window.map(|c| format!(". This also ends the window to bring {name} back (it ran to {})", date(c["undo_until_ms"].as_u64().unwrap_or(0)))).unwrap_or_default();
    let mut steps = vec![Step { id: "data", text: format!("Delete everything Ergon holds for {name}: {files} file{}, with their workspace, chats, memory, requests and saved logins. This cannot be undone{ends}", plural(files)), later: false }];
    if mail::directory(ctx.root).iter().any(|e| is_entry_of(e, &user)) {
        steps.push(Step { id: "directory", text: format!("Take {name} out of the mail directory"), later: false });
    }
    steps.push(Step { id: "shared", text: format!("Replace {name}'s name, email address and ID in the shared company records (notes, mail log, files list, spaces, earlier change records) with \"a former team member\". What those notes and files say stays. A line saying this erasure happened stays in the change record with {name}'s name, and so does a short note of who was erased, kept outside the backups so a restored one cannot bring them back"), later: false });
    let exports = exports_of(ctx, &name).len();
    if exports > 0 {
        steps.push(Step { id: "exports", text: format!("Delete the {exports} export{} of {name}'s data in Data exports folders. Hand them over first if anyone still needs them", plural(exports)), later: false });
    }
    steps.push(Step { id: "account", text: format!("Delete {name}'s account, so the email address can be used again"), later: false });
    let held = backups_holding(ctx.root, &person.id);
    if held > 0 {
        steps.push(Step { id: "backups", text: format!("Take {name}'s files, name and email address out of the {held} earlier backup{} that {} them. The backups stay, so every restore point is kept", plural(held), if held == 1 { "holds" } else { "hold" }), later: false });
    }
    if backup::load_backup_config(&ctx.root.data_dir).offsite.kind == "s3" {
        steps.push(Step { id: "offsite", text: format!("Backups in your S3 bucket are out of Ergon's reach: delete the ones that hold {name}'s data there, or set the bucket to expire old backups"), later: true });
    }
    steps.push(Step { id: "stays", text: format!("Files already copied to a colleague (the handover copy too) and mail already handed on stay. Anything held in Microsoft, Google or other apps is not touched, and imported company data tables are not changed. {name}'s first name alone is not searched for in notes"), later: true });
    Ok(Plan { title: "Erase a person's data for good?".to_string(), summary: format!("Erase {name}'s data and account"), yes: "Erase for good".to_string(), hold: true, steps })
}

/// The administrator's word that the AI provider's no-training setting is on: Box Health stays amber until then.
fn plan_provider(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let (url, host) = (text(p, "url"), crate::watch::provider_host(&text(p, "url")));
    if crate::watch::provider_confirmed(&ctx.root.data_dir, &url, now_millis()) {
        return Err(format!("data training at {host} is already confirmed off"));
    }
    Ok(Plan {
        title: format!("Is data training off at {host}?"),
        summary: format!("Record that data training is off at {host}"),
        yes: "Yes, it is off".to_string(),
        hold: false,
        steps: vec![Step { id: "confirm", text: format!("Record that you turned off data training (and request logging, where {host} has it) in your {host} account. Ergon cannot see {host}'s settings, so this is your word. Box Health stays amber until then, and asks again in a year or if the AI service changes"), later: false }],
    })
}

fn plan_retention(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let of = Kind::parse(&text(p, "of")).ok_or("retention covers chat, mail or files")?;
    let days = p["days"].as_u64().unwrap_or(0);
    let (what, noun) = (of.word(), match of { Kind::Chat => "chat", Kind::Mail => "mail copies", Kind::Files => "files" });
    if retention::days(ctx.root, of) == Some(days).filter(|d| *d > 0) {
        return Err(if days == 0 { format!("{what} is already kept for good") } else { format!("{what} is already kept for {}", span(days)) });
    }
    if days == 0 {
        return Ok(Plan {
            title: format!("Keep all {what}?"),
            summary: format!("Stop deleting old {what}"),
            yes: "Keep everything".to_string(),
            hold: false,
            steps: vec![Step { id: "rule", text: format!("Stop deleting old {noun}, so they are kept again. What was already deleted stays deleted"), later: false }],
        });
    }
    let people = ctx.people.read().unwrap_or_else(|e| e.into_inner()).people.clone();
    let n = retention::sweep(ctx.root, &people, &HashMap::new(), of, days, true);
    let (rule, later) = match of {
        Kind::Chat => (format!("Delete chat older than {} for everyone, once an hour from now on. Right now that is {n} message{}. This cannot be undone", span(days), plural(n)), "What the agents learned from those chats (memory), files and company records stay"),
        Kind::Mail => (format!("Delete the company's mail copies older than {} (the routed mail log, and the customer email text saved on estimate cases), once an hour from now on. Right now that is {n} of them. This cannot be undone", span(days)), "Mail in people's own mailboxes (Outlook, Gmail and so on), mail already imported as data, and what the agents learned from mail stay"),
        Kind::Files => (format!("Delete files nobody has changed in {}, from everyone's workspace and the company files, with their older copies, once an hour from now on. Right now that is {n} file{}. This cannot be undone", span(days), plural(n)), "Hidden app files, chat, mail copies, imported data tables and what the agents learned stay"),
    };
    let mut steps = vec![Step { id: "rule", text: rule, later: false }, Step { id: "memory", text: later.to_string(), later: true }];
    steps.extend(backups_step(ctx, &format!("the old {noun}")));
    Ok(Plan { title: format!("Delete old {what}?"), summary: format!("Keep {what} for {}, then delete it", span(days)), yes: format!("Delete old {what}"), hold: true, steps })
}

fn patch_plan(root: &Config, p: &Value) -> Result<Plan, String> {
    let o = crate::pc_inventory::describe(&root.data_dir, p)?;
    Ok(Plan { title: o.title, summary: o.summary, yes: o.yes, hold: false, steps: o.steps.into_iter().map(|(id, text, later)| Step { id, text, later }).collect() })
}

/// The IT desk's own offer to install what is waiting on the PCs that are behind: one card, unless it is already waiting or was just turned down.
/// Returns the card's summary when one was posted.
pub fn propose_patch(root: &Config, dir: &Path, payload: &Value, now: u64) -> Option<String> {
    let plan = patch_plan(root, payload).ok()?;
    if crate::pc_inventory::already_offered(&records::load_decisions(dir), &payload["pcs"], now) {
        return None;
    }
    records::add_decision_with(dir, KIND, &plan.summary, None, "", json!({"payload": payload, "steps": plan.steps_json(), "title": plan.title, "yes": plan.yes, "hold": plan.hold}));
    Some(plan.summary)
}

/// "Update Ergon": the newest version is tried on a copy of the company's recent work, then installed or held back.
/// When a version was already held back, this installs it on purpose instead, after a yes that repeats why.
/// What a person must do for a version that is installed to start: on a PC Ergon runs as a service, so only a restart of the computer does it.
const RESTART: &str = "Ergon is next restarted (on a PC, when the computer restarts)";

fn plan_update(ctx: &Ctx) -> Result<Plan, String> {
    if let Some((version, line)) = crate::update::held_on_disk(&ctx.root.data_dir) {
        return Ok(Plan {
            title: format!("Install version {version} anyway?"),
            summary: format!("Install version {version}, which was held back"),
            yes: "Install it anyway".to_string(),
            hold: false,
            steps: vec![
                Step { id: "install", text: format!("Install version {version} even though it was held back. {line} The version now running is kept, and Ergon goes back to it by itself if the new one does not start"), later: false },
                Step { id: "restart", text: format!("Version {version} starts when {RESTART}"), later: true },
            ],
        });
    }
    Ok(Plan {
        title: "Update Ergon?".to_string(),
        summary: "Update Ergon to the newest version".to_string(),
        yes: "Update Ergon".to_string(),
        hold: false,
        steps: vec![
            Step { id: "try", text: "Try the newest version on a copy of your last tasks first. Nothing is sent from the copy and it is deleted afterwards. This takes a few minutes".to_string(), later: false },
            Step { id: "install", text: "If none of them got worse and it does not cost clearly more than this version, install it. Otherwise it is held back, and I say here why".to_string(), later: false },
            Step { id: "restart", text: format!("The new version starts when {RESTART}"), later: true },
        ],
    })
}

fn apply_update(ctx: &Ctx, plan: &Plan, entry: Value) -> Result<String, String> {
    let step = |id: &'static str, r: Result<String, String>| finish(ctx, entry.clone(), plan, vec![(id, r)], json!({}));
    let Some(updater) = ctx.updater.clone() else { return step("install", Err("this box cannot install updates from here".to_string())) };
    if crate::update::held_on_disk(&ctx.root.data_dir).is_some() {
        return step("install", updater.apply_authorized_anyway().map(|v| format!("Installed version {v}")));
    }
    let snap = updater.check_now();
    if snap["available"] != true {
        return step("try", Ok(snap["error"].as_str().map_or("Ergon is already on the newest version. Nothing was changed".to_string(), |e| format!("Could not look for a newer version: {e}"))));
    }
    // The try takes minutes: it runs on its own, and the asking chat hears what became of it.
    let version = snap["latest"].as_str().unwrap_or("the newest version").to_string();
    let tell = ctx.tell.clone();
    std::thread::spawn(move || {
        let held = |u: &crate::update::Updater| u.snapshot()["held"]["line"].is_string();
        let said = match updater.apply_authorized() {
            Ok(v) => format!("I tried version {v} on a copy of your recent work and none of it got worse, so it is installed. It starts when {RESTART}."),
            Err(e) if held(&updater) => format!("{e} Say \"install the held update anyway\" if you want it regardless."),
            Err(e) => format!("Ergon was not updated: {e}"),
        };
        crate::logging::info("ergon::update", &said);
        if let Some(tell) = tell {
            tell(said);
        }
    });
    // Not "Done": nothing is finished yet.
    step("try", Ok(format!("Trying version {version} on a copy of your recent tasks. It takes a few minutes; I will say here how it went, installed or held back with the reason"))).map(|s| s.replacen("Done.", "Started.", 1))
}

/// The backups an administrator can restore, newest first. The safety copies a restore leaves are not among them.
fn restorable(root: &Config, kind: &str) -> Vec<backup::BackupListEntry> {
    let dir = backup::load_backup_config(&root.data_dir).effective_local_dir(&root.data_dir);
    backup::list_backups(&dir).into_iter().filter(|b| b.kind == kind).collect()
}

/// "2026-12-08 02:00 UTC": when a backup was taken.
fn when(b: &backup::BackupListEntry) -> String {
    match b.created_at_utc.as_deref() {
        Some(t) if t.len() >= 16 => format!("{} UTC", t[..16].replace('T', " ")),
        _ => date(b.modified_ms),
    }
}

/// "2026-12-08 02:00:03": the second a backup was taken (what a person or the agent can ask for).
fn stamp(b: &backup::BackupListEntry) -> String {
    match b.created_at_utc.as_deref() {
        Some(t) if t.len() >= 19 => t[..19].replace('T', " "),
        _ => date(b.modified_ms),
    }
}

/// The date (UTC) a backup's file name carries, as 2026-12-08.
fn backup_day(name: &str) -> Option<String> {
    let d = name.strip_prefix("ergon-backup-")?.get(..8)?;
    Some(format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..8]))
}

/// "Restore last night's backup": everything goes back to how it was when the backup was taken, after a safety copy.
fn plan_restore_backup(ctx: &Ctx, p: &Value) -> Result<Plan, String> {
    let name = text(p, "backup");
    let b = restorable(ctx.root, "backup").into_iter().chain(restorable(ctx.root, "pre_restore")).find(|b| b.name == name).ok_or("that backup is not on this server any more")?;
    let taken = when(&b);
    // Only the text changes when a new backup lands between the ask and the yes, never the step ids the yes is checked against.
    let others: Vec<String> = restorable(ctx.root, &b.kind).iter().filter(|o| o.name != b.name).take(6).map(|o| format!("{} UTC", stamp(o))).collect();
    let others = if others.is_empty() { String::new() } else { format!(". Other backups you can ask for instead, by date and time: {}", others.join("; ")) };
    let (title, summary) = if b.kind == "pre_restore" {
        (format!("Undo the last restore, back to how things were at {taken}?"), format!("Undo the last restore: back to how things were at {taken}"))
    } else {
        (format!("Restore the backup from {taken}?"), format!("Restore the backup from {taken}"))
    };
    Ok(Plan {
        title,
        summary,
        yes: "Restore it".to_string(),
        hold: false,
        steps: vec![
            Step { id: "safety", text: "First save a safety copy of everything as it is now, in the backups folder, so this can be undone".to_string(), later: false },
            Step { id: "restore", text: format!("Put everything back as it was at {taken}: files, accounts, settings and records. Whatever was made or changed since then is replaced, and accounts made since are removed, so those people can no longer sign in"), later: false },
            Step { id: "left", text: format!("The backups themselves and the downloaded add-ons (voice, the document reader, the memory model) are not touched{others}"), later: true },
        ],
    })
}

fn apply_restore_backup(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    if crate::RUNS_IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        return Err("tasks are still running. Ask again once they have finished, so none of them is cut off half way".to_string());
    }
    let name = text(p, "backup");
    let dir = backup::load_backup_config(&ctx.root.data_dir).effective_local_dir(&ctx.root.data_dir);
    let zip = backup::resolve_confined_backup_path(&dir, &name)?;
    let done = restore_from_backup(&zip, &ctx.root.data_dir, true).map_err(|e| crate::watch::plain_restore_failure(&e)).map(|s| {
        let safety = s.pre_restore_snapshot.map(|n| format!(" A safety copy of what was there before is in the backups folder as {n}.")).unwrap_or_default();
        format!("Put {} files back from the backup {name}.{safety}", s.restored_files)
    });
    finish(ctx, entry, plan, vec![("restore", done)], json!({"backup": name}))
}

/// The one way a backup is restored for a person who asked for it (the screen, the agent and `ergon restore`):
/// restore it, take out again everyone erased since, and tell Box Health how it went. Not told: a refusal to
/// overwrite data without `force`, which is no restore that failed.
pub fn restore_from_backup(archive: &Path, data_dir: &Path, force: bool) -> Result<backup::RestoreSummary, String> {
    let done = backup::restore_backup(archive, data_dir, force);
    let name = archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match &done {
        Ok(s) => {
            replay_erasures(data_dir);
            crate::watch::note_restore(data_dir, &name, Ok((s.restored_files, s.total_bytes)));
        }
        Err(e) if !force && e.contains("pass --force") => {}
        Err(e) => crate::watch::note_restore(data_dir, &name, Err(e)),
    }
    done
}

/// Parks one change for approval in the asking administrator's own list.
pub fn request(ctx: &Ctx, requester_person_id: &str, requester_dir: &Path, input: &Value, thread_id: &str) -> Result<Value, String> {
    if !ctx.auth.has_users() && input["kind"].as_str() != Some("update") {
        return Err("sign-in is not turned on yet: create the first administrator account before managing people".to_string());
    }
    if !ctx.auth.role_for_person(requester_person_id).is_admin() {
        return Err("only an administrator can ask for this".to_string());
    }
    let payload = canonical(ctx, requester_person_id, input)?;
    let plan = plan(ctx, &payload)?;
    if payload["kind"] == "sign_in" {
        crate::company_sign_in::keep_secret(ctx.root, input)?;
    }
    if let Some(existing) = records::load_decisions(requester_dir)
        .into_iter()
        .find(|d| d["status"] == "pending" && d["kind"] == KIND && d["payload"] == payload)
    {
        return Ok(json!({"decision_id": existing["id"], "summary": existing["summary"], "steps": existing["steps"]}));
    }
    let id = records::add_decision_with(
        requester_dir,
        KIND,
        &plan.summary,
        None,
        thread_id,
        json!({"payload": payload, "steps": plan.steps_json(), "title": plan.title, "yes": plan.yes, "hold": plan.hold}),
    );
    Ok(json!({"decision_id": id, "summary": plan.summary, "steps": plan.steps_json()}))
}

/// The steps an administrator follows in their provider's pages to set up company sign-in. Asks for nothing.
pub fn sign_in_guide(ctx: &Ctx, requester_person_id: &str, input: &Value) -> Result<String, String> {
    if !ctx.auth.role_for_person(requester_person_id).is_admin() {
        return Err("only an administrator can ask for this".to_string());
    }
    let now = if ctx.auth.oidc_enabled() { "Company sign-in is already on; a sign_in request changes it." } else { "Company sign-in is off now." };
    Ok(format!("{now}\n{}", crate::company_sign_in::guide(&text(input, "provider").to_ascii_lowercase())?))
}

// ---------------------------------------------------------------------------
// Doing
// ---------------------------------------------------------------------------

/// Runs an approved change. The text it returns is what the administrator reads afterwards.
pub fn settle(ctx: &Ctx, approver_person_id: &str, decision: &Value, approved: bool) -> String {
    let payload = &decision["payload"];
    let kind = text(payload, "kind");
    let id = format!("it-{}", now_millis());
    let base = json!({"id": id, "kind": kind, "ts": now_millis(), "summary": decision["summary"], "requested_by": payload["requested_by"], "decided_by": approver_person_id, "decision_id": decision["id"]});
    if !approved {
        let mut e = base;
        e["state"] = json!("denied");
        let _ = record(ctx.root, e);
        if kind == "sign_in" {
            let _ = crate::company_sign_in::keep_secret(ctx.root, &json!({}));
        }
        return "You said no. Nothing was changed.".to_string();
    }
    if !ctx.auth.role_for_person(approver_person_id).is_admin() {
        return "Only an administrator can approve this. Nothing was changed.".to_string();
    }
    let plan = match plan(ctx, payload) {
        Ok(p) => p,
        Err(e) => return format!("Nothing was changed: {e}."),
    };
    let ids = |v: &Value| v.as_array().map(|a| a.iter().map(|s| text(s, "id")).collect::<Vec<_>>()).unwrap_or_default();
    if ids(&plan.steps_json()) != ids(&decision["steps"]) {
        return "Nothing was changed: things changed since this was asked. Please ask again to see the new checklist.".to_string();
    }
    let outcome = match kind.as_str() {
        "joiner" => apply_joiner(ctx, payload, &plan, base),
        "leaver" => apply_leaver(ctx, payload, &plan, base),
        "restore" => apply_restore(ctx, payload, &plan, base),
        "export" => apply_export(ctx, approver_person_id, payload, &plan, base),
        "erase" => apply_erase(ctx, payload, &plan, base),
        "retention" => apply_retention(ctx, payload, &plan, base),
        "patch" => apply_patch(ctx, payload, &plan, base),
        "provider" => apply_provider(ctx, approver_person_id, payload, &plan, base),
        "sign_in" => crate::company_sign_in::apply(ctx.auth, ctx.root, payload).and_then(|m| finish(ctx, base, &plan, vec![("turn_on", Ok(m))], json!({}))),
        "update" => apply_update(ctx, &plan, base),
        "restore_backup" => apply_restore_backup(ctx, payload, &plan, base),
        "rings" => crate::update_rings::apply(&ctx.root.data_dir, payload).and_then(|m| finish(ctx, base, &plan, vec![("rings", Ok(m))], json!({}))),
        _ => Err("unknown change".to_string()),
    };
    outcome.unwrap_or_else(|e| format!("Nothing was changed: {e}."))
}

type Done = Vec<(&'static str, Result<String, String>)>;

fn finish(ctx: &Ctx, mut entry: Value, plan: &Plan, done: Done, extra: Value) -> Result<String, String> {
    let failed = done.iter().filter(|(_, r)| r.is_err()).count();
    entry["state"] = json!(if failed == 0 { "done" } else { "partial" });
    entry["steps"] = Value::Array(
        done.iter()
            .map(|(id, r)| json!({"id": id, "ok": r.is_ok(), "result": r.clone().unwrap_or_else(|e| e)}))
            .collect(),
    );
    if let Some(o) = extra.as_object() {
        for (k, v) in o {
            entry[k] = v.clone();
        }
    }
    record(ctx.root, entry)?;
    let mut lines = vec![if failed == 0 { "Done.".to_string() } else { format!("Done, except {failed} step{} that failed.", if failed == 1 { "" } else { "s" }) }];
    for (id, r) in &done {
        match r {
            Ok(m) => lines.push(format!("✓ {m}")),
            Err(e) => lines.push(format!("✗ {id}: {e}")),
        }
    }
    // Only what the person must do is a to-do; the rest is what was left as it is.
    for s in plan.steps.iter().filter(|s| s.later) {
        lines.push(format!("{}: {}", later_label(s.id), s.text));
    }
    Ok(lines.join("\n"))
}

fn apply_joiner(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let (name, email) = (text(p, "name"), text(p, "email"));
    let role = Role::parse_strict(&text(p, "role")).unwrap_or(Role::Member);
    let user = ctx
        .auth
        .create_user_pending(&email, role.as_str(), Some(&name), Some(&email), ctx.people, ctx.root)
        .map_err(|(_, e)| e)?;
    let person = person_of(ctx, &user)?;
    let cfg = ctx.root.person_config(&person);
    let mut done: Done = vec![("account", Ok(format!("Created {name}'s account ({email})")))];
    done.push((
        "suite",
        std::fs::create_dir_all(&cfg.workspace_dir).map_err(|e| e.to_string()).map(|_| {
            let ids: Vec<&str> = starter_set(role).iter().copied().filter(|id| ctx.library.get(id).is_some()).collect();
            library::with_suite_lock(&cfg.data_dir, || {
                let mut suite = library::load_suite(&cfg.data_dir);
                for id in &ids {
                    suite.install(id);
                }
                library::save_suite(&cfg.data_dir, &suite);
            });
            format!("Gave {}'s agent {} starter helpers and tasks", first_name(&name), ids.len())
        }),
    ));
    done.push((
        "directory",
        (|| {
            let mut dir = mail::directory(ctx.root);
            if !dir.iter().any(|e| e["id"] == person.id.as_str()) {
                dir.push(json!({"id": person.id, "name": name, "role": role_label(role), "email": email, "area": "", "duties": []}));
                mail::set_directory(ctx.root, &Value::Array(dir))?;
            }
            Ok(format!("Added {name} to the mail directory"))
        })(),
    ));
    finish(ctx, entry, plan, done, json!({"user_id": user.id, "person_id": person.id, "name": name}))
}

fn apply_leaver(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let succ = find_user(ctx, &text(p, "successor_id"))?;
    let (person, sperson) = (person_of(ctx, &user)?, person_of(ctx, &succ)?);
    let (cfg, scfg) = (ctx.root.person_config(&person), ctx.root.person_config(&sperson));
    let (name, sname) = (user.display_name.clone(), succ.display_name.clone());
    let days = p["window_days"].as_u64().unwrap_or(DEFAULT_WINDOW_DAYS);
    let has = |id: &str| plan.steps.iter().any(|s| s.id == id);
    let mut done: Done = Vec::new();
    // Turning the account off comes first: if it fails, nothing else has been touched.
    ctx.auth.update_user(&user.id, &json!({"disabled": true}), ctx.people, ctx.root).map_err(|(_, e)| e)?;
    done.push(("disable", Ok(format!("Turned off {name}'s sign-in and ended their open sessions"))));
    if has("network") {
        done.push(("network", crate::tailnet::remove_person(&user).map(|n| format!("Took {n} of {name}'s devices off the company network"))));
    }
    let mut snapshot = json!({"successor_id": succ.id, "successor_name": sname});
    if has("keys") {
        done.push((
            "keys",
            (|| {
                let mine: Vec<_> = crate::auth::list_api_keys(&ctx.root.data_dir).into_iter().filter(|k| k.person_id == user.person_id).collect();
                for k in &mine {
                    crate::auth::revoke_api_key(&ctx.root.data_dir, &k.id)?;
                }
                crate::clear_person_model_override(&cfg.data_dir)?;
                Ok(format!("Cancelled {} access key(s) and their personal AI key", mine.len()))
            })(),
        ));
    }
    if has("logins") {
        done.push((
            "logins",
            (|| {
                for prov in PROVIDERS {
                    plugin_cloud::disconnect_provider(&cfg.data_dir, prov)?;
                }
                for prefix in VAULT_PREFIXES {
                    secret_store::sync_prefix_secrets(&cfg.data_dir, prefix, &Default::default())?;
                }
                Ok(format!("Deleted the sign-ins and saved logins held for {name}"))
            })(),
        ));
    }
    if has("files") {
        done.push((
            "files",
            (|| {
                let (n, bytes) = people_files(&cfg.workspace_dir);
                if n > MAX_COPY_FILES || bytes > MAX_COPY_BYTES {
                    return Err(format!("too much to copy automatically ({n} files); copy them by hand"));
                }
                let into = scfg.workspace_dir.join(format!("From {}", flat(&name, 60).replace(['/', '\\'], "-")));
                let copied = copy_tree(&cfg.workspace_dir, &into)?;
                Ok(format!("Copied {copied} file(s) to {sname}"))
            })(),
        ));
    }
    if has("mail") {
        done.push((
            "mail",
            (|| {
                let mut dir = mail::directory(ctx.root);
                let at = dir.iter().position(|e| is_entry_of(e, &user));
                let Some(at) = at else { return Ok("Nothing to hand over in the mail directory".to_string()) };
                let entry = dir.remove(at);
                snapshot["directory_entry"] = entry.clone();
                let duties: Vec<String> = entry["duties"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
                let mut added = Vec::new();
                if let Some(s) = dir.iter_mut().find(|e| e["id"] == sperson.id.as_str()) {
                    let mut have: Vec<String> = s["duties"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
                    for d in duties {
                        if !have.iter().any(|h| h.eq_ignore_ascii_case(&d)) {
                            added.push(d.clone());
                            have.push(d);
                        }
                    }
                    s["duties"] = json!(have);
                }
                mail::set_directory(ctx.root, &Value::Array(dir))?;
                let moved = mail::reassign_owner(ctx.root, &person.id, &sperson.id)?;
                snapshot["duties_added"] = json!(added);
                snapshot["person_id"] = json!(person.id);
                snapshot["successor_person_id"] = json!(sperson.id);
                snapshot["messages_moved"] = json!(moved);
                Ok(format!("{sname} now handles {name}'s mail ({} earlier message(s) moved)", moved.len()))
            })(),
        ));
    }
    finish(
        ctx,
        entry,
        plan,
        done,
        json!({"user_id": user.id, "name": name, "undo_until_ms": now_millis() + days * DAY_MS, "snapshot": snapshot}),
    )
}

fn apply_restore(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let rec = open_leaver(ctx.root, &user.id).ok_or("nothing to bring back")?;
    let snap = &rec["snapshot"];
    let name = user.display_name.clone();
    let mut done: Done = Vec::new();
    ctx.auth.update_user(&user.id, &json!({"disabled": false}), ctx.people, ctx.root).map_err(|(_, e)| e)?;
    done.push(("enable", Ok(format!("Turned {name}'s sign-in back on"))));
    if snap["directory_entry"].is_object() {
        done.push((
            "mail",
            (|| {
                let mut dir = mail::directory(ctx.root);
                let sid = text(snap, "successor_person_id");
                let added: Vec<String> = snap["duties_added"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
                if let Some(s) = dir.iter_mut().find(|e| e["id"] == sid.as_str()) {
                    let keep: Vec<Value> = s["duties"].as_array().into_iter().flatten().filter(|d| !added.iter().any(|a| d.as_str().is_some_and(|d| d.eq_ignore_ascii_case(a)))).cloned().collect();
                    s["duties"] = json!(keep);
                }
                if !dir.iter().any(|e| e["id"] == snap["directory_entry"]["id"]) {
                    dir.push(snap["directory_entry"].clone());
                }
                mail::set_directory(ctx.root, &Value::Array(dir))?;
                let ids: Vec<String> = snap["messages_moved"].as_array().into_iter().flatten().filter_map(|d| d.as_str().map(str::to_string)).collect();
                let back = mail::restore_owner(ctx.root, &ids, &text(snap, "person_id"), &sid)?;
                Ok(format!("Put {name} back in the mail directory ({back} message(s) returned)"))
            })(),
        ));
    }
    update_record(ctx.root, &text(&rec, "id"), |e| e["state"] = json!("restored"));
    finish(ctx, entry, plan, done, json!({"user_id": user.id, "name": name}))
}

/// Where each person stands on the sign-ins they still owe, for the admin's checklist.
fn apply_export(ctx: &Ctx, approver: &str, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let (_, cfg) = own_folder(ctx, &user)?;
    let mine = ctx.root.person_config(&person_by_id(ctx, approver).ok_or("the approver has no workspace on this box")?);
    let folder = mine.workspace_dir.join("Data exports");
    let file = format!("{}{}.zip", export_prefix(&user.display_name), date(now_millis()));
    let made = std::fs::create_dir_all(&folder).map_err(|e| e.to_string()).and_then(|_| {
        // The vault is left out, and so is the folder the zip lands in when someone exports themselves.
        backup::build_backup_archive(&cfg.data_dir, &[secret_store::vault_path(&cfg.data_dir), folder.clone()], &folder.join(&file))
    });
    let done: Done = vec![("zip", made.map(|b| format!("Saved {} file{} ({} KB) as \"Data exports/{file}\" in your files", b.manifest.file_count, plural(b.manifest.file_count), b.zip_len / 1024)))];
    finish(ctx, entry, plan, done, json!({"user_id": user.id, "name": user.display_name}))
}

/// The account is gone: the person leaves the people list too.
fn drop_person(root: &Config, people: &RwLock<PeopleState>, person_id: &str) {
    let mut ps = people.write().unwrap_or_else(|e| e.into_inner());
    ps.people.retain(|x| x.id != person_id);
    if ps.active == person_id {
        ps.active = ps.people.first().map(|x| x.id.clone()).unwrap_or_default();
    }
    ps.save(root);
}

fn leave_directory(root: &Config, gone: impl Fn(&Value) -> bool) -> Result<(), String> {
    let mut dir = mail::directory(root);
    dir.retain(|e| !gone(e));
    mail::set_directory(root, &Value::Array(dir))
}

/// Every earlier backup that holds the person is rewritten without them, so the restore points stay. Any that cannot
/// be rewritten are named: they still hold the person.
fn clean_backups(ctx: &Ctx, who: &Who, alias: &str, name: &str) -> Result<String, String> {
    let prefix = format!("people/{}/", who.person_id);
    let (mut cleaned, mut failed) = (0, Vec::new());
    for dir in backup_dirs(ctx.root) {
        for b in backup::backups_holding(&dir, &prefix) {
            match backup::rewrite_backup(&b.path, &|rel, bytes| erasure::clean_member(rel, bytes, who, alias)) {
                Ok(()) => cleaned += 1,
                Err(e) => failed.push(format!("{} ({e})", b.name)),
            }
        }
    }
    if failed.is_empty() {
        Ok(format!("Took {name} out of {cleaned} earlier backup{}; they stay as restore points", plural(cleaned)))
    } else {
        Err(format!("took {name} out of {cleaned} earlier backup{} but not out of {}; those still hold them", plural(cleaned), failed.join("; ")))
    }
}

fn apply_erase(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let user = find_user(ctx, &text(p, "user_id"))?;
    let (person, cfg) = own_folder(ctx, &user)?;
    // Only ever a folder directly under people/, never the company's own.
    if cfg.data_dir != ctx.root.data_dir.join("people").join(&person.id) || person.id.contains(['/', '\\']) || person.id.starts_with('.') {
        return Err(format!("{}'s folder is not where Ergon expects it", user.display_name));
    }
    let name = user.display_name.clone();
    let who = Who::of(&user);
    let has = |id: &str| plan.steps.iter().any(|s| s.id == id);
    // Written down before anything goes, so a restore of an older backup cleans them out again even if this stops half way.
    erasure::note(&ctx.root.data_dir, &who)?;
    let (files, _) = people_files(&cfg.data_dir);
    let mut done: Done = vec![(
        "data",
        match std::fs::remove_dir_all(&cfg.data_dir) {
            Ok(()) => Ok(format!("Deleted {files} file{} held for {name}", plural(files))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok("There was nothing left to delete".to_string()),
            Err(e) => Err(e.to_string()),
        },
    )];
    // If their files could not all go, the account stays so the erase can be asked for again.
    if done[0].1.is_ok() {
        if has("directory") {
            done.push(("directory", leave_directory(ctx.root, |e| is_entry_of(e, &user)).map(|_| format!("Took {name} out of the mail directory"))));
        }
        scrub_snapshots(ctx.root, &user.id);
        let alias = erasure::alias();
        let changed = erasure::scrub_shared(&ctx.root.data_dir, &who, &alias);
        done.push(("shared", Ok(format!("Replaced {name} in {changed} shared record file{}", plural(changed)))));
        if has("exports") {
            let exports = exports_of(ctx, &name);
            let gone = exports.iter().filter(|f| std::fs::remove_file(f).is_ok()).count();
            done.push(("exports", if gone == exports.len() { Ok(format!("Deleted {gone} export{} of {name}'s data", plural(gone))) } else { Err(format!("deleted {gone} of {} exports", exports.len())) }));
        }
        done.push((
            "account",
            ctx.auth.delete_user(&user.id).map_err(|(_, e)| e).map(|_| {
                drop_person(ctx.root, ctx.people, &person.id);
                format!("Deleted {name}'s account")
            }),
        ));
        if has("backups") {
            done.push(("backups", clean_backups(ctx, &who, &alias, &name)));
        }
    }
    finish(ctx, entry, plan, done, json!({"user_id": user.id, "name": name}))
}

/// After a backup is restored: everyone erased since it was taken is removed from it again (folder, account, mail
/// directory entry, shared records). The note of who was erased survives a restore, the backup does not hold it.
pub fn replay_erasures(data_dir: &Path) -> usize {
    let tombs = erasure::noted(data_dir);
    if tombs.is_empty() {
        return 0;
    }
    let root = Config { data_dir: data_dir.to_path_buf(), workspace_dir: data_dir.join("workspace"), memory_path: data_dir.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let auth = AuthStore::load(data_dir);
    let people = RwLock::new(PeopleState::load(&root));
    for w in &tombs {
        if crate::valid_person_id(&w.person_id) && w.person_id != "default" {
            let _ = std::fs::remove_dir_all(data_dir.join("people").join(&w.person_id));
        }
        let _ = leave_directory(&root, |e| entry_of(e, &w.person_id, Some(w.email.as_str()).filter(|m| !m.is_empty())));
        scrub_snapshots(&root, &w.user_id);
        erasure::scrub_shared(data_dir, w, &erasure::alias());
        let _ = auth.delete_user(&w.user_id);
        drop_person(&root, &people, &w.person_id);
    }
    tombs.len()
}

fn apply_provider(ctx: &Ctx, approver: &str, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let (url, by) = (text(p, "url"), person_by_id(ctx, approver).map(|x| x.name).unwrap_or_else(|| "an administrator".to_string()));
    let host = crate::watch::provider_host(&url);
    let done = crate::watch::confirm_provider_no_training(&ctx.root.data_dir, &url, &by, now_millis()).map(|_| format!("Recorded that {host} is set not to train on or keep what Ergon sends it"));
    finish(ctx, entry, plan, vec![("confirm", done)], json!({"url": url}))
}

fn apply_retention(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let of = Kind::parse(&text(p, "of")).ok_or("retention covers chat, mail or files")?;
    let days = p["days"].as_u64().unwrap_or(0);
    let rule = retention::set_days(ctx.root, of, Some(days).filter(|d| *d > 0)).map(|_| {
        if days == 0 { format!("{} is kept again", of.word()) } else { format!("{} older than {} is deleted from now on, within the hour and then once an hour", of.word(), span(days)) }
    });
    finish(ctx, entry, plan, vec![("rule", rule)], json!({"of": of.word(), "days": days}))
}

fn apply_patch(ctx: &Ctx, p: &Value, plan: &Plan, entry: Value) -> Result<String, String> {
    let queued = crate::pc_inventory::queue(&ctx.root.data_dir, p, &text(&entry, "decided_by"));
    finish(ctx, entry, plan, vec![("updates", queued)], json!({"when": p["when"], "pcs": p["pcs"]}))
}

pub fn status(ctx: &Ctx) -> Value {
    let rows: Vec<Value> = changes(ctx.root)
        .into_iter()
        .filter(|c| c["kind"] == "joiner" && c["state"] != "denied")
        .rev()
        .take(20)
        .map(|c| {
            let user = find_user(ctx, &text(&c, "user_id")).ok();
            let dir = user.as_ref().and_then(|u| person_of(ctx, u).ok()).map(|p| ctx.root.person_config(&p).data_dir);
            let signed_in = user.as_ref().is_some_and(|u| u.last_login_ms.is_some());
            let connected: Vec<&str> = dir.map(|d| connected_providers(&d)).unwrap_or_default();
            json!({"name": c["name"], "state": c["state"], "signed_in": signed_in, "apps_connected": connected})
        })
        .collect();
    json!({"joiners": rows, "changes": changes(ctx.root).into_iter().rev().take(50).collect::<Vec<_>>(), "network": crate::tailnet::login_server()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_starter_item_is_in_the_baseline() {
        let ids: Vec<String> = crate::baseline::office_items().into_iter().map(|i| i.id).collect();
        for role in [Role::Admin, Role::Pm, Role::Ae, Role::Office, Role::Installer, Role::Member] {
            for id in starter_set(role) {
                assert!(ids.iter().any(|i| i == id), "{id} missing from the baseline library");
            }
        }
    }
}
