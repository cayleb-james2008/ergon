//! Company Organization Structure (`<root_data_dir>/company/org.json`).
//!
//! Stores:
//! - Teams (`id`, `name`, `lead_id`, `members`)
//! - Reporting lines (`person_id -> manager_id`)
//! - Data-driven role-to-permission mappings (`permissions`), defaulting to the
//!   six built-in roles (`admin`, `pm`, `ae`, `office`, `installer`, `member`)
//!   when absent while supporting arbitrary company-defined roles.

use crate::auth::Role;
use crate::company_db::company_dir;
use crate::records::valid_entity_id;
use crate::tools::atomic_write_bytes_with_mode;
use crate::{backup_corrupt, slugify, valid_person_id};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

pub const PERM_ADMIN: &str = "admin";
pub const PERM_MANAGE_CLIENTS: &str = "manage_clients";
pub const PERM_VIEW_INVOICES: &str = "view_invoices";
pub const PERM_MANAGE_INVOICES: &str = "manage_invoices";
pub const PERM_MANAGE_WORKSPACE_POLICY: &str = "manage_workspace_policy";
pub const PERM_WRITE_COMPANY_MEMORY: &str = "write_company_memory";
pub const PERM_MANAGE_WORKFLOWS: &str = "manage_workflows";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub lead_id: String,
    pub members: Vec<String>,
}

impl Team {
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "lead_id": self.lead_id,
            "members": self.members,
        })
    }

    pub fn has_member(&self, person_id: &str) -> bool {
        (!self.lead_id.is_empty() && self.lead_id == person_id)
            || self.members.iter().any(|m| m == person_id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompanyOrg {
    pub teams: Vec<Team>,
    pub reporting: BTreeMap<String, String>,
    /// Effective permissions (built-in defaults merged with overrides/custom roles).
    pub permissions: BTreeMap<String, Vec<String>>,
    /// Only the custom/override entries explicitly stored in `company/org.json`.
    pub custom_permissions: BTreeMap<String, Vec<String>>,
}

pub fn org_path(root_data_dir: &Path) -> PathBuf {
    company_dir(root_data_dir).join("org.json")
}

/// Default role-to-permission map matching the 6 legacy built-in roles.
pub fn default_permissions() -> BTreeMap<String, Vec<String>> {
    let mut map = BTreeMap::new();
    let s = |list: &[&str]| -> Vec<String> { list.iter().map(|x| (*x).to_string()).collect() };
    map.insert(
        "admin".to_string(),
        s(&[
            PERM_ADMIN,
            PERM_MANAGE_CLIENTS,
            PERM_VIEW_INVOICES,
            PERM_MANAGE_INVOICES,
            PERM_MANAGE_WORKSPACE_POLICY,
            PERM_WRITE_COMPANY_MEMORY,
            PERM_MANAGE_WORKFLOWS,
        ]),
    );
    map.insert(
        "pm".to_string(),
        s(&[
            PERM_MANAGE_CLIENTS,
            PERM_VIEW_INVOICES,
            PERM_MANAGE_WORKSPACE_POLICY,
            PERM_WRITE_COMPANY_MEMORY,
            PERM_MANAGE_WORKFLOWS,
        ]),
    );
    map.insert(
        "ae".to_string(),
        s(&[
            PERM_MANAGE_CLIENTS,
            PERM_VIEW_INVOICES,
            PERM_MANAGE_INVOICES,
            PERM_MANAGE_WORKSPACE_POLICY,
            PERM_WRITE_COMPANY_MEMORY,
            PERM_MANAGE_WORKFLOWS,
        ]),
    );
    map.insert(
        "office".to_string(),
        s(&[
            PERM_MANAGE_CLIENTS,
            PERM_VIEW_INVOICES,
            PERM_MANAGE_INVOICES,
            PERM_MANAGE_WORKSPACE_POLICY,
            PERM_WRITE_COMPANY_MEMORY,
            PERM_MANAGE_WORKFLOWS,
        ]),
    );
    map.insert("installer".to_string(), Vec::new());
    map.insert("member".to_string(), Vec::new());
    map
}

fn with_org_lock<T>(root_data_dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(org_path(root_data_dir));
    f()
}

fn normalize_perm_list(arr: &[Value]) -> Result<Vec<String>, (u16, String)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in arr {
        let Some(raw) = item.as_str() else {
            return Err((400, "permissions entries must be strings".to_string()));
        };
        let norm = raw.trim().to_ascii_lowercase();
        if !valid_entity_id(&norm) {
            return Err((
                400,
                format!("invalid permission '{raw}': must be 1..=64 lowercase alphanumeric, '-', or '_'"),
            ));
        }
        if seen.insert(norm.clone()) {
            out.push(norm);
        }
    }
    Ok(out)
}

pub fn parse_and_validate_org(v: &Value) -> Result<CompanyOrg, (u16, String)> {
    let Some(obj) = v.as_object() else {
        return Err((400, "org payload must be a JSON object".to_string()));
    };

    let mut teams = Vec::new();
    let mut team_ids = HashSet::new();
    if let Some(arr) = obj.get("teams").and_then(Value::as_array) {
        for raw_team in arr {
            let name = raw_team["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .or_else(|| raw_team["id"].as_str().map(str::trim).filter(|s| !s.is_empty()))
                .ok_or_else(|| (400, "each team requires a name or id".to_string()))?
                .to_string();
            let id = raw_team["id"]
                .as_str()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| slugify(&name));
            if !valid_entity_id(&id) {
                return Err((
                    400,
                    format!("invalid team id '{id}': must be 1..=64 lowercase alphanumeric, '-', or '_'"),
                ));
            }
            if !team_ids.insert(id.clone()) {
                return Err((400, format!("duplicate team id '{id}'")));
            }
            let lead_id = raw_team["lead_id"]
                .as_str()
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            if !lead_id.is_empty() && !valid_person_id(&lead_id) {
                return Err((400, format!("invalid lead_id '{lead_id}' in team '{id}'")));
            }
            let mut members = Vec::new();
            let mut seen_members = HashSet::new();
            if let Some(marr) = raw_team["members"].as_array() {
                for mv in marr {
                    let Some(m) = mv.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        return Err((400, format!("team '{id}' members must be non-empty person ids")));
                    };
                    if !valid_person_id(m) {
                        return Err((400, format!("invalid member person_id '{m}' in team '{id}'")));
                    }
                    if seen_members.insert(m.to_string()) {
                        members.push(m.to_string());
                    }
                }
            }
            if !lead_id.is_empty() && seen_members.insert(lead_id.clone()) {
                members.insert(0, lead_id.clone());
            }
            teams.push(Team {
                id,
                name,
                lead_id,
                members,
            });
        }
    }

    let mut reporting = BTreeMap::new();
    if let Some(rep_obj) = obj.get("reporting").and_then(Value::as_object) {
        for (pid_raw, mgr_val) in rep_obj {
            let pid = pid_raw.trim();
            if !valid_person_id(pid) {
                return Err((400, format!("invalid person_id '{pid}' in reporting")));
            }
            let Some(mgr_raw) = mgr_val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                continue;
            };
            if !valid_person_id(mgr_raw) {
                return Err((400, format!("invalid manager_id '{mgr_raw}' in reporting")));
            }
            if pid == mgr_raw {
                return Err((400, format!("reporting cycle: '{pid}' cannot report to themselves")));
            }
            reporting.insert(pid.to_string(), mgr_raw.to_string());
        }
    }
    // Reject reporting cycles (A -> B -> A).
    for start in reporting.keys() {
        let mut cur = start.as_str();
        let mut visited = HashSet::new();
        while let Some(next) = reporting.get(cur) {
            if !visited.insert(cur) {
                return Err((400, format!("reporting cycle detected involving '{start}'")));
            }
            cur = next.as_str();
        }
    }

    let mut permissions = default_permissions();
    let mut custom_permissions = BTreeMap::new();
    if let Some(perm_obj) = obj.get("permissions").and_then(Value::as_object) {
        for (role_raw, list_val) in perm_obj {
            let role_norm = role_raw.trim().to_ascii_lowercase();
            if !valid_entity_id(&role_norm) {
                return Err((
                    400,
                    format!("invalid role '{role_raw}': must be 1..=64 lowercase alphanumeric, '-', or '_'"),
                ));
            }
            let Some(arr) = list_val.as_array() else {
                return Err((400, format!("permissions for role '{role_norm}' must be an array")));
            };
            let perms = normalize_perm_list(arr)?;
            permissions.insert(role_norm.clone(), perms.clone());
            custom_permissions.insert(role_norm, perms);
        }
    }

    Ok(CompanyOrg {
        teams,
        reporting,
        permissions,
        custom_permissions,
    })
}

impl CompanyOrg {
    pub fn to_json(&self) -> Value {
        json!({
            "teams": self.teams.iter().map(Team::to_json).collect::<Vec<_>>(),
            "reporting": self.reporting,
            "permissions": self.permissions,
        })
    }

    fn to_storage_json(&self) -> Value {
        let mut root = json!({
            "teams": self.teams.iter().map(Team::to_json).collect::<Vec<_>>(),
            "reporting": self.reporting,
        });
        if !self.custom_permissions.is_empty() {
            root["permissions"] = json!(self.custom_permissions);
        }
        root
    }

    pub fn find_team(&self, team_ref: &str) -> Option<&Team> {
        let want = team_ref.trim();
        if want.is_empty() {
            return None;
        }
        let want_slug = slugify(want);
        self.teams.iter().find(|t| {
            t.id.eq_ignore_ascii_case(want)
                || t.name.eq_ignore_ascii_case(want)
                || (!want_slug.is_empty() && slugify(&t.name) == want_slug)
        })
    }

    pub fn is_team_member(&self, person_id: &str, team_ref: &str) -> bool {
        self.find_team(team_ref)
            .is_some_and(|t| t.has_member(person_id))
    }

    pub fn teams_for(&self, person_id: &str) -> Vec<String> {
        self.teams
            .iter()
            .filter(|t| t.has_member(person_id))
            .map(|t| t.id.clone())
            .collect()
    }

    pub fn manager_of(&self, person_id: &str) -> Option<&str> {
        self.reporting
            .get(person_id)
            .map(String::as_str)
            .filter(|m| !m.is_empty() && *m != person_id)
    }

    pub fn is_valid_role(&self, role_name: &str) -> bool {
        let r = role_name.trim().to_ascii_lowercase();
        Role::parse_strict(&r).is_some() || self.permissions.contains_key(&r)
    }

    pub fn role_has_permission(&self, role_name: &str, perm: &str) -> bool {
        let r = role_name.trim().to_ascii_lowercase();
        let Some(perms) = self.permissions.get(&r) else {
            return false;
        };
        let has = |p: &str| perms.iter().any(|x| x.eq_ignore_ascii_case(p));
        if has(PERM_ADMIN) || has(perm) {
            return true;
        }
        match perm {
            PERM_WRITE_COMPANY_MEMORY | PERM_MANAGE_WORKFLOWS => has(PERM_MANAGE_CLIENTS),
            _ => false,
        }
    }
}

fn load_org_unlocked(root_data_dir: &Path, backup_if_corrupt: bool) -> CompanyOrg {
    let path = org_path(root_data_dir);
    let Ok(bytes) = std::fs::read(&path) else {
        return CompanyOrg {
            permissions: default_permissions(),
            ..Default::default()
        };
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return CompanyOrg {
            permissions: default_permissions(),
            ..Default::default()
        };
    };
    let Ok(v) = serde_json::from_str::<Value>(text) else {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        return CompanyOrg {
            permissions: default_permissions(),
            ..Default::default()
        };
    };
    parse_and_validate_org(&v).unwrap_or_else(|_| {
        if backup_if_corrupt {
            let _ = backup_corrupt(&path);
        }
        CompanyOrg {
            permissions: default_permissions(),
            ..Default::default()
        }
    })
}

pub fn load_org(root_data_dir: &Path) -> CompanyOrg {
    with_org_lock(root_data_dir, || load_org_unlocked(root_data_dir, false))
}

pub fn save_org(root_data_dir: &Path, org: &CompanyOrg) -> Result<(), (u16, String)> {
    with_org_lock(root_data_dir, || {
        let path = org_path(root_data_dir);
        let payload = org.to_storage_json();
        let serialized = serde_json::to_string_pretty(&payload)
            .map_err(|e| (500, format!("serialize company org: {e}")))?;
        atomic_write_bytes_with_mode(&path, serialized.as_bytes(), Some(0o600))
            .map_err(|e| (500, format!("save company org: {e}")))
    })
}

pub fn update_org(root_data_dir: &Path, v: &Value) -> Result<CompanyOrg, (u16, String)> {
    let org = parse_and_validate_org(v)?;
    save_org(root_data_dir, &org)?;
    Ok(org)
}

pub fn manager_of(root_data_dir: &Path, person_id: &str) -> Option<String> {
    load_org(root_data_dir)
        .manager_of(person_id)
        .map(str::to_string)
}

pub fn is_team_member(root_data_dir: &Path, person_id: &str, team_ref: &str) -> bool {
    load_org(root_data_dir).is_team_member(person_id, team_ref)
}

pub fn is_valid_role(root_data_dir: &Path, role_name: &str) -> bool {
    load_org(root_data_dir).is_valid_role(role_name)
}

pub fn role_has_permission(root_data_dir: &Path, role_name: &str, perm: &str) -> bool {
    load_org(root_data_dir).role_has_permission(role_name, perm)
}

/// Resolve `team:<name>` to a team lead (if not the sender) or the next eligible
/// team member in `available_person_ids` (team queue).
pub fn resolve_team_target(
    root_data_dir: &Path,
    team_ref: &str,
    from_person_id: &str,
    available_person_ids: &[String],
) -> Result<String, String> {
    let org = load_org(root_data_dir);
    let Some(team) = org.find_team(team_ref) else {
        return Err(format!("team '{team_ref}' not found"));
    };
    let in_roster = |pid: &str| available_person_ids.iter().any(|id| id == pid);
    if !team.lead_id.is_empty() && team.lead_id != from_person_id && in_roster(&team.lead_id) {
        return Ok(team.lead_id.clone());
    }
    if let Some(member) = team
        .members
        .iter()
        .find(|m| m.as_str() != from_person_id && m.as_str() != "default" && in_roster(m))
    {
        return Ok(member.clone());
    }
    if !team.lead_id.is_empty() && team.lead_id == from_person_id && in_roster(&team.lead_id) {
        return Ok(team.lead_id.clone());
    }
    Err(format!(
        "team '{}' has no eligible member available for handoff",
        team.name
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn tmp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("ergon-org-{label}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_cover_all_six_legacy_roles_when_org_json_absent() {
        let dir = tmp_dir("defaults");
        let org = load_org(&dir);
        assert!(org.teams.is_empty());
        assert!(org.reporting.is_empty());
        for r in Role::ALL {
            assert!(org.is_valid_role(r), "missing default role {r}");
        }
        assert!(org.role_has_permission("admin", PERM_ADMIN));
        assert!(org.role_has_permission("pm", PERM_MANAGE_CLIENTS));
        assert!(!org.role_has_permission("pm", PERM_MANAGE_INVOICES));
        assert!(org.role_has_permission("ae", PERM_MANAGE_INVOICES));
        assert!(org.role_has_permission("office", PERM_MANAGE_INVOICES));
        assert!(!org.role_has_permission("installer", PERM_MANAGE_CLIENTS));
        assert!(!org.role_has_permission("member", PERM_VIEW_INVOICES));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validates_cycles_and_supports_custom_roles_and_team_routing() {
        let dir = tmp_dir("custom");
        let err = update_org(
            &dir,
            &json!({
                "reporting": { "a": "b", "b": "a" }
            }),
        )
        .unwrap_err();
        assert_eq!(err.0, 400);
        assert!(err.1.contains("cycle"));

        let saved = update_org(
            &dir,
            &json!({
                "teams": [{
                    "id": "field-ops",
                    "name": "Field Ops",
                    "lead_id": "carol",
                    "members": ["carol", "bob"]
                }],
                "reporting": {
                    "bob": "carol",
                    "carol": "alice"
                },
                "permissions": {
                    "dispatcher": ["manage_clients", "view_invoices"]
                }
            }),
        )
        .unwrap();
        assert!(saved.is_team_member("carol", "field-ops"));
        assert!(saved.is_team_member("bob", "Field Ops"));
        assert!(!saved.is_team_member("alice", "field-ops"));
        assert_eq!(manager_of(&dir, "bob").as_deref(), Some("carol"));
        assert_eq!(manager_of(&dir, "alice"), None);
        assert!(is_valid_role(&dir, "dispatcher"));
        assert!(role_has_permission(&dir, "dispatcher", PERM_MANAGE_CLIENTS));
        assert!(role_has_permission(&dir, "dispatcher", PERM_WRITE_COMPANY_MEMORY));
        assert!(!role_has_permission(&dir, "dispatcher", PERM_MANAGE_INVOICES));
        assert!(role_has_permission(&dir, "pm", PERM_MANAGE_CLIENTS));

        let roster = vec!["alice".into(), "carol".into(), "bob".into()];
        assert_eq!(
            resolve_team_target(&dir, "field-ops", "alice", &roster).unwrap(),
            "carol"
        );
        assert_eq!(
            resolve_team_target(&dir, "Field Ops", "carol", &roster).unwrap(),
            "bob"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
