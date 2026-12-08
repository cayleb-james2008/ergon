//! Default App Plugin Library + Auto-Updating Catalog & Hybrid Cloud/Local Runtime.
//!
//! Ergon loads its curated baseline catalog (`catalog/plugins.json`, 37 workplace
//! apps across Google Workspace, Microsoft 365 & Outlook, Business Apps, and On-Device Local)
//! and merges in live curated catalog updates and Official MCP Registry community apps
//! from `crate::plugin_registry`.
//!
//! Plugins run **locally on-device** when offline-capable or switch seamlessly to **cloud** mode
//! once bound to one-click OAuth2, Connectors, or 1-click installed apps (`install_plugin`).
//! Consequential external writes always park as Approve/Deny cards on `/phone` and Today.

use crate::plugin_registry::{self, DynamicPluginSpec};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{connectors, mcp, parse_url_host_port, plugin_cloud, records, Config};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};


fn with_plugins_lock<T>(dir: &Path, f: impl FnOnce() -> T) -> T {
    lock_file!(plugins_path(dir));
    f()
}

pub fn plugins_path(person_data_dir: &Path) -> PathBuf {
    person_data_dir.join("plugins.json")
}

#[derive(Clone, Debug)]
pub struct PluginPersonSetting {
    pub enabled: bool,
    pub preferred_mode: String, // "auto" | "local" | "cloud"
    pub updated_ms: u64,
}

impl PluginPersonSetting {
    fn from_json(v: &Value, default_enabled: bool) -> Self {
        let enabled = v["enabled"].as_bool().unwrap_or(default_enabled);
        let preferred_mode = match v["preferred_mode"].as_str().unwrap_or("auto") {
            "local" => "local".to_string(),
            "cloud" => "cloud".to_string(),
            _ => "auto".to_string(),
        };
        let updated_ms = v["updated_ms"].as_u64().unwrap_or(0);
        Self {
            enabled,
            preferred_mode,
            updated_ms,
        }
    }

    fn to_json(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "preferred_mode": self.preferred_mode,
            "updated_ms": self.updated_ms,
        })
    }
}

#[derive(Clone, Debug)]
pub struct InstalledPluginRecord {
    pub plugin_id: String,
    pub mcp_server_id: String,
    pub installed_ms: u64,
    pub spec: DynamicPluginSpec,
}

impl InstalledPluginRecord {
    fn from_json(id: &str, v: &Value) -> Option<Self> {
        let mcp_server_id = v["mcp_server_id"].as_str()?.trim().to_string();
        if mcp_server_id.is_empty() {
            return None;
        }
        let spec = DynamicPluginSpec::from_json(&v["spec"], "community_registry")?;
        Some(Self {
            plugin_id: id.to_string(),
            mcp_server_id,
            installed_ms: v["installed_ms"].as_u64().unwrap_or(0),
            spec,
        })
    }

    fn to_json(&self) -> Value {
        json!({
            "plugin_id": self.plugin_id,
            "mcp_server_id": self.mcp_server_id,
            "installed_ms": self.installed_ms,
            "spec": self.spec.to_storage_json(),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct PluginsStore {
    pub settings: BTreeMap<String, PluginPersonSetting>,
    pub installed: BTreeMap<String, InstalledPluginRecord>,
    pub dismissed_recommendations: Vec<String>,
}

impl PluginsStore {
    fn load_unlocked(person_data_dir: &Path) -> Self {
        let path = plugins_path(person_data_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return Self::default();
        };
        let mut installed = BTreeMap::new();
        if let Some(obj) = val["installed"].as_object() {
            for (k, v) in obj {
                if let Some(rec) = InstalledPluginRecord::from_json(k, v) {
                    installed.insert(k.clone(), rec);
                }
            }
        }
        let baseline = plugin_registry::embedded_baseline();
        let mut settings = BTreeMap::new();
        if let Some(obj) = val["settings"].as_object() {
            for (k, v) in obj {
                let default_enabled = installed
                    .get(k.as_str())
                    .map(|r| r.spec.default_enabled)
                    .or_else(|| {
                        baseline
                            .iter()
                            .find(|p| p.id == k.as_str())
                            .map(|p| p.default_enabled)
                    })
                    .unwrap_or(false);
                settings.insert(k.clone(), PluginPersonSetting::from_json(v, default_enabled));
            }
        }
        let mut seen_dismissed = HashSet::new();
        let dismissed_recommendations = val["dismissed_recommendations"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.trim().to_string()))
                    .filter(|s| !s.is_empty() && seen_dismissed.insert(s.clone()))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            settings,
            installed,
            dismissed_recommendations,
        }
    }

    fn save_unlocked(&self, person_data_dir: &Path) -> Result<(), String> {
        let mut settings_obj = serde_json::Map::new();
        for (k, v) in &self.settings {
            settings_obj.insert(k.clone(), v.to_json());
        }
        let mut installed_obj = serde_json::Map::new();
        for (k, v) in &self.installed {
            installed_obj.insert(k.clone(), v.to_json());
        }
        let body = serde_json::to_string_pretty(&json!({
            "settings": settings_obj,
            "installed": installed_obj,
            "dismissed_recommendations": self.dismissed_recommendations,
        }))
        .map_err(|e| format!("serialize plugins: {e}"))?;
        atomic_write_bytes_with_mode(&plugins_path(person_data_dir), body.as_bytes(), Some(0o600))
            .map_err(|e| format!("write plugins.json: {e}"))
    }
}

pub fn catalog_for_person(person_data_dir: &Path) -> Vec<DynamicPluginSpec> {
    let root = records::infer_root_data_dir(person_data_dir);
    let mut list = plugin_registry::merged_catalog(&root);
    let mut seen: HashSet<String> = list.iter().map(|p| p.id.clone()).collect();
    let store = with_plugins_lock(person_data_dir, || {
        let path = plugins_path(person_data_dir);
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return BTreeMap::new();
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return BTreeMap::new();
        };
        let mut map = BTreeMap::new();
        if let Some(obj) = val["installed"].as_object() {
            for (k, v) in obj {
                if let Some(rec) = InstalledPluginRecord::from_json(k, v) {
                    map.insert(k.clone(), rec);
                }
            }
        }
        map
    });
    for rec in store.into_values() {
        if seen.insert(rec.spec.id.clone()) {
            list.push(rec.spec);
        }
    }
    list.extend(crate::app_connect::plugin_specs(person_data_dir).into_iter().filter(|p| seen.insert(p.id.clone())));
    list
}

pub fn find_plugin_for_person(person_data_dir: &Path, id: &str) -> Option<DynamicPluginSpec> {
    let key = id.trim();
    catalog_for_person(person_data_dir)
        .into_iter()
        .find(|p| p.id == key)
}

pub fn find_plugin(id: &str) -> Option<DynamicPluginSpec> {
    let base = plugin_registry::embedded_baseline();
    plugin_registry::find_in_catalog(&base, id)
}

#[derive(Clone, Debug)]
struct CloudMatch {
    connector_id: Option<String>,
    connector_name: Option<String>,
    trigger_id: Option<String>,
    trigger_name: Option<String>,
    mcp_server_id: Option<String>,
    mcp_server_name: Option<String>,
}

fn host_matches(candidate: &str, patterns: &[String]) -> bool {
    let low = candidate.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    patterns.iter().any(|pat| {
        let p = pat.to_ascii_lowercase();
        low == p || low.ends_with(&format!(".{p}"))
    })
}

fn detect_cloud_match(
    spec: &DynamicPluginSpec,
    connectors_snapshot: &Value,
    mcp_snapshot: &Value,
    installed_rec: Option<&InstalledPluginRecord>,
) -> Option<CloudMatch> {
    let mcp_servers = mcp_snapshot["servers"].as_array();
    let mcp_len = mcp_servers
        .map(|a| a.iter().filter(|s| s["enabled"].as_bool() == Some(true)).count())
        .unwrap_or(0);

    if spec.id == "local-mcp-bridge" {
        if mcp_len > 0 {
            return Some(CloudMatch {
                connector_id: None,
                connector_name: Some(format!("{mcp_len} MCP server(s)")),
                trigger_id: None,
                trigger_name: None,
                mcp_server_id: None,
                mcp_server_name: None,
            });
        }
        return None;
    }

    let mut matched = CloudMatch {
        connector_id: None,
        connector_name: None,
        trigger_id: None,
        trigger_name: None,
        mcp_server_id: None,
        mcp_server_name: None,
    };

    if let Some(rec) = installed_rec {
        if let Some(servers) = mcp_servers {
            if let Some(srv) = servers
                .iter()
                .find(|s| s["id"].as_str() == Some(rec.mcp_server_id.as_str()) && s["enabled"].as_bool() == Some(true))
            {
                matched.mcp_server_id = srv["id"].as_str().map(str::to_string);
                matched.mcp_server_name = srv["name"].as_str().map(str::to_string);
            }
        }
    }

    if let Some(preset) = spec.connect_preset.as_ref() {
        if !preset.match_hosts.is_empty() {
            if let Some(outbound) = connectors_snapshot["outbound"].as_array() {
                for c in outbound {
                    if c["enabled"].as_bool() != Some(true) {
                        continue;
                    }
                    let url = c["url"].as_str().unwrap_or("");
                    let uhost = parse_url_host_port(url).map(|(h, _)| h).unwrap_or_default();
                    let smtp_host = c["smtp_config"]["host"].as_str().unwrap_or("");
                    if host_matches(&uhost, &preset.match_hosts)
                        || host_matches(smtp_host, &preset.match_hosts)
                    {
                        matched.connector_id = c["id"].as_str().map(str::to_string);
                        matched.connector_name = c["name"].as_str().map(str::to_string);
                        break;
                    }
                }
            }

            if let Some(triggers) = connectors_snapshot["triggers"].as_array() {
                for t in triggers {
                    if t["enabled"].as_bool() != Some(true) {
                        continue;
                    }
                    if t["kind"].as_str() == Some("imap_poll") {
                        let imap_host = t["imap_config"]["host"].as_str().unwrap_or("");
                        if host_matches(imap_host, &preset.match_hosts) {
                            matched.trigger_id = t["id"].as_str().map(str::to_string);
                            matched.trigger_name = t["name"].as_str().map(str::to_string);
                            break;
                        }
                    }
                }
            }
        }
    }

    if matched.connector_id.is_some()
        || matched.trigger_id.is_some()
        || matched.mcp_server_id.is_some()
    {
        Some(matched)
    } else {
        None
    }
}

fn resolve_plugin_json(
    spec: &DynamicPluginSpec,
    setting: &PluginPersonSetting,
    cloud_match: Option<&CloudMatch>,
    oauth_provider: Option<&'static str>,
    oauth_label: Option<&str>,
    installed_rec: Option<&InstalledPluginRecord>,
) -> Value {
    let oauth_connected = oauth_label.is_some();
    let installed = installed_rec.is_some();
    let cloud_connected = cloud_match.is_some() || oauth_connected;
    let effective_mode = match setting.preferred_mode.as_str() {
        "local" if spec.local_ready => "local",
        "cloud" => "cloud",
        _ => {
            if cloud_connected && spec.local_ready {
                "hybrid"
            } else if cloud_connected {
                "cloud"
            } else if spec.local_ready {
                "local"
            } else {
                "cloud"
            }
        }
    };

    let status = if !setting.enabled && !cloud_connected {
        "available"
    } else if cloud_connected && spec.local_ready {
        "connected_hybrid"
    } else if cloud_connected {
        "connected_cloud"
    } else if spec.local_ready {
        "active_local"
    } else {
        "enabled_needs_auth"
    };

    let mut via_parts: Vec<String> = Vec::new();
    if let Some(o) = oauth_label {
        via_parts.push(o.to_string());
    }
    if let Some(m) = cloud_match {
        match (m.connector_name.as_deref(), m.trigger_name.as_deref()) {
            (Some(c), Some(t)) => via_parts.push(format!("{c} + {t}")),
            (Some(c), None) => via_parts.push(c.to_string()),
            (None, Some(t)) => via_parts.push(t.to_string()),
            (None, None) => {}
        }
        if let Some(ref mn) = m.mcp_server_name {
            via_parts.push(format!("Installed ({mn})"));
        }
    }
    let connected_via = if via_parts.is_empty() {
        None
    } else {
        Some(via_parts.join(" · "))
    };

    json!({
        "id": spec.id,
        "suite": spec.suite,
        "suite_label": spec.suite_label,
        "name": spec.name,
        "tagline": spec.tagline,
        "description": spec.description,
        "mode": spec.mode,
        "transport": spec.transport,
        "local_ready": spec.local_ready,
        "default_enabled": spec.default_enabled,
        "version": spec.version,
        "source": spec.source,
        "installed": installed,
        "enabled": setting.enabled || cloud_connected,
        "preferred_mode": setting.preferred_mode,
        "effective_mode": effective_mode,
        "status": status,
        "cloud_connected": cloud_connected,
        "oauth_provider": oauth_provider,
        "oauth_connected": oauth_connected,
        "connected_via": connected_via,
        "linked_connector_id": cloud_match.and_then(|m| m.connector_id.clone()),
        "linked_trigger_id": cloud_match.and_then(|m| m.trigger_id.clone()),
        "linked_mcp_server_id": installed_rec.map(|r| r.mcp_server_id.clone()),
        "actions": spec.actions.iter().map(|a| a.to_json()).collect::<Vec<_>>(),
        "connect_preset": spec.connect_preset.as_ref().map(|p| p.to_public_json()),
        "install_spec": spec.install_spec.as_ref().map(|i| i.to_json()),
        "website_url": spec.website_url,
        "repository_url": spec.repository_url,
    })
}

pub fn list_plugins_json(person_data_dir: &Path) -> Value {
    list_plugins_with_scan(person_data_dir, false)
}

fn list_plugins_with_scan(person_data_dir: &Path, rescan_host: bool) -> Value {
    let policy = crate::load_workspace_policy(person_data_dir);
    let connectors_snap = connectors::list_connectors_json(person_data_dir, &policy);
    let mcp_snap = mcp::list_mcp_servers_json(person_data_dir, &policy);
    let google_label = plugin_cloud::connected_account_label(person_data_dir, "google");
    let ms_label = plugin_cloud::connected_account_label(person_data_dir, "microsoft");

    let catalog = catalog_for_person(person_data_dir);
    let store = with_plugins_lock(person_data_dir, || PluginsStore::load_unlocked(person_data_dir));
    let mut plugins = Vec::with_capacity(catalog.len());
    let mut enabled_count = 0usize;
    let mut local_active = 0usize;
    let mut cloud_connected = 0usize;

    for spec in &catalog {
        let setting = store.settings.get(&spec.id).cloned().unwrap_or(PluginPersonSetting {
            enabled: spec.default_enabled,
            preferred_mode: "auto".to_string(),
            updated_ms: 0,
        });
        let installed_rec = store.installed.get(&spec.id);
        let cm = detect_cloud_match(spec, &connectors_snap, &mcp_snap, installed_rec);
        let oauth_prov = plugin_cloud::provider_for_plugin(&spec.id);
        let oauth_lbl = match oauth_prov {
            Some("google") => google_label.as_deref(),
            Some("microsoft") => ms_label.as_deref(),
            _ => None,
        };
        let mut entry = resolve_plugin_json(
            spec,
            &setting,
            cm.as_ref(),
            oauth_prov,
            oauth_lbl,
            installed_rec,
        );
        if crate::app_connect::is_app(spec) && crate::app_connect::signed_in(person_data_dir, &spec.id) {
            entry["cloud_connected"] = json!(true);
            entry["status"] = json!("connected_cloud");
        }
        if entry["enabled"].as_bool() == Some(true) {
            enabled_count += 1;
        }
        match entry["status"].as_str() {
            Some("active_local") | Some("connected_hybrid") => local_active += 1,
            _ => {}
        }
        if entry["cloud_connected"].as_bool() == Some(true) {
            cloud_connected += 1;
        }
        plugins.push(entry);
    }

    let root = records::infer_root_data_dir(person_data_dir);
    let dismissed_set: HashSet<String> = store.dismissed_recommendations.iter().cloned().collect();
    let google_oauth_configured = plugin_cloud::is_provider_configured(&root, "google");
    let ms_oauth_configured = plugin_cloud::is_provider_configured(&root, "microsoft");
    let recs: Vec<Value> = crate::plugin_detect::detect_recommendations_for_plugins(
        person_data_dir,
        &plugins,
        &dismissed_set,
        google_oauth_configured,
        ms_oauth_configured,
        policy.block_outbound_fetch,
        rescan_host,
    )
    .into_iter()
    .map(|r| r.to_json())
    .collect();

    json!({
        "plugins": plugins,
        "recommendations": recs,
        "summary": {
            "total": catalog.len(),
            "enabled_count": enabled_count,
            "local_active": local_active,
            "cloud_connected": cloud_connected,
            "recommended_count": recs.len(),
        },
        "registry": plugin_registry::registry_status_json(&root),
    })
}

pub fn recommendations_json(person_data_dir: &Path, rescan_host: bool) -> Value {
    let full = list_plugins_with_scan(person_data_dir, rescan_host);
    let dismissed_count = with_plugins_lock(person_data_dir, || {
        PluginsStore::load_unlocked(person_data_dir)
            .dismissed_recommendations
            .len()
    });
    let recs = full["recommendations"].as_array().cloned().unwrap_or_default();
    json!({
        "recommendations": recs,
        "count": recs.len(),
        "dismissed_count": dismissed_count,
    })
}

pub fn dismiss_recommendation(person_data_dir: &Path, plugin_id: &str) -> Result<Value, String> {
    let key = plugin_id.trim().to_string();
    if key.is_empty() {
        return Err("plugin_id is required".to_string());
    }
    with_plugins_lock(person_data_dir, || {
        let mut store = PluginsStore::load_unlocked(person_data_dir);
        if !store.dismissed_recommendations.iter().any(|x| x == &key) {
            store.dismissed_recommendations.push(key);
        }
        store.save_unlocked(person_data_dir)
    })?;
    Ok(recommendations_json(person_data_dir, false))
}

pub fn reset_dismissed_recommendations(person_data_dir: &Path) -> Result<Value, String> {
    with_plugins_lock(person_data_dir, || {
        let mut store = PluginsStore::load_unlocked(person_data_dir);
        store.dismissed_recommendations.clear();
        store.save_unlocked(person_data_dir)
    })?;
    Ok(recommendations_json(person_data_dir, false))
}

pub fn toggle_plugin(
    person_data_dir: &Path,
    plugin_id: &str,
    enabled: Option<bool>,
    preferred_mode: Option<&str>,
) -> Result<Value, String> {
    let spec = find_plugin_for_person(person_data_dir, plugin_id)
        .ok_or_else(|| format!("unknown plugin id: {plugin_id}"))?;
    if let Some(m) = preferred_mode {
        if !matches!(m, "auto" | "local" | "cloud") {
            return Err("preferred_mode must be auto, local, or cloud".to_string());
        }
    }

    with_plugins_lock(person_data_dir, || {
        let mut store = PluginsStore::load_unlocked(person_data_dir);
        let cur = store
            .settings
            .get(&spec.id)
            .cloned()
            .unwrap_or(PluginPersonSetting {
                enabled: spec.default_enabled,
                preferred_mode: "auto".to_string(),
                updated_ms: 0,
            });
        let next = PluginPersonSetting {
            enabled: enabled.unwrap_or(cur.enabled),
            preferred_mode: preferred_mode
                .map(str::to_string)
                .unwrap_or(cur.preferred_mode),
            updated_ms: records::now_millis(),
        };
        store.settings.insert(spec.id.clone(), next);
        store.save_unlocked(person_data_dir)?;
        Ok::<(), String>(())
    })?;

    let full = list_plugins_json(person_data_dir);
    full["plugins"]
        .as_array()
        .and_then(|arr| arr.iter().find(|p| p["id"].as_str() == Some(spec.id.as_str())).cloned())
        .ok_or_else(|| "plugin saved but could not reload".to_string())
}

pub fn install_registry_plugin(
    root_data_dir: &Path,
    person_data_dir: &Path,
    body: &Value,
    is_admin: bool,
) -> Result<Value, (u16, String)> {
    // A client-written spec can name any command to run: only an admin may supply one.
    if !is_admin && !body["spec"].is_null() {
        return Err((403, "only an admin can install a plugin from a custom spec; pick one from the catalog".to_string()));
    }
    let plugin_id = body["plugin_id"].as_str().unwrap_or("").trim().to_string();
    let spec = if !plugin_id.is_empty() {
        find_plugin_for_person(person_data_dir, &plugin_id).or_else(|| {
            if body["spec"].is_object() {
                DynamicPluginSpec::from_json(&body["spec"], "community_registry")
            } else {
                None
            }
        })
    } else if body["spec"].is_object() {
        DynamicPluginSpec::from_json(&body["spec"], "community_registry")
    } else {
        None
    }
    .ok_or_else(|| (400, "valid plugin_id or spec is required".to_string()))?;
    // A stdio plugin runs a program on the server, so installing one is an admin decision.
    if !is_admin && spec.install_spec.as_ref().is_some_and(|i| i.transport == "stdio") {
        return Err((403, format!("only an admin can install {}: it runs a program on the server", spec.name)));
    }

    let credentials = if body["credentials"].is_object() {
        &body["credentials"]
    } else {
        body
    };
    let (mcp_server_id, _server_json) =
        plugin_registry::build_mcp_server_from_plugin(person_data_dir, &spec, credentials)?;

    let now = records::now_millis();
    with_plugins_lock(person_data_dir, || {
        let mut store = PluginsStore::load_unlocked(person_data_dir);
        store.installed.insert(
            spec.id.clone(),
            InstalledPluginRecord {
                plugin_id: spec.id.clone(),
                mcp_server_id: mcp_server_id.clone(),
                installed_ms: now,
                spec: spec.clone(),
            },
        );
        store.settings.insert(
            spec.id.clone(),
            PluginPersonSetting {
                enabled: true,
                preferred_mode: "auto".to_string(),
                updated_ms: now,
            },
        );
        store.save_unlocked(person_data_dir)
    })
    .map_err(|e| (500, e))?;

    let _ = root_data_dir;
    let full = list_plugins_json(person_data_dir);
    let plugin = full["plugins"]
        .as_array()
        .and_then(|arr| arr.iter().find(|p| p["id"].as_str() == Some(spec.id.as_str())).cloned())
        .unwrap_or_else(|| spec.to_storage_json());
    Ok(json!({
        "ok": true,
        "plugin": plugin,
        "mcp_server_id": mcp_server_id,
    }))
}

pub fn uninstall_registry_plugin(
    person_data_dir: &Path,
    plugin_id: &str,
) -> Result<Value, (u16, String)> {
    let key = plugin_id.trim();
    if key.is_empty() {
        return Err((400, "plugin_id is required".to_string()));
    }
    let removed_mcp_id = with_plugins_lock(person_data_dir, || {
        let mut store = PluginsStore::load_unlocked(person_data_dir);
        let rec = store.installed.remove(key);
        if let Some(s) = store.settings.get_mut(key) {
            s.enabled = false;
            s.updated_ms = records::now_millis();
        }
        store
            .save_unlocked(person_data_dir)
            .map_err(|e| (500, e))?;
        Ok::<Option<String>, (u16, String)>(rec.map(|r| r.mcp_server_id))
    })?;

    if let Some(mid) = removed_mcp_id {
        let _ = mcp::delete_mcp_server(person_data_dir, &mid);
    }

    Ok(json!({
        "ok": true,
        "plugin_id": key,
        "plugins": list_plugins_json(person_data_dir)["plugins"].clone(),
    }))
}

/// Compact summary injected into the employee agent system prompt so the agent
/// knows both its local on-device capabilities and any connected cloud apps.
pub fn prompt_summary(person_data_dir: &Path) -> String {
    let data = list_plugins_json(person_data_dir);
    let mut lines = Vec::new();
    if let Some(arr) = data["plugins"].as_array() {
        for p in arr {
            if p["enabled"].as_bool() != Some(true) {
                continue;
            }
            let id = p["id"].as_str().unwrap_or("");
            let name = p["name"].as_str().unwrap_or("");
            lines.push(format!("         - {id} ({name}): {}", action_list(p)));
        }
        // The company uses it, this person has not signed in: one call shows them the button.
        let root = records::infer_root_data_dir(person_data_dir);
        for (provider, label, call) in [
            ("microsoft", "Microsoft 365 mail, calendar and files", "outlook-mail"),
            ("google", "Gmail, Google Calendar and Drive", "google-gmail"),
        ] {
            if !oauth_signed_in(arr, provider) && plugin_cloud::is_provider_configured(&root, provider) {
                lines.push(format!(
                    "         - {label}: your person has NOT signed in yet. When a task needs it, call use_app {{\"app\": \"{call}\", \"action\": \"read_inbox\"}} once (that shows them a sign-in button), do the rest of the ask, and say in one sentence that this part waits for the button."
                ));
            }
        }
    }
    lines.join("\n")
}

fn oauth_signed_in(plugins: &[Value], provider: &str) -> bool {
    plugins.iter().any(|p| p["oauth_provider"] == provider && p["oauth_connected"] == true)
}

/// Apps the task names that the company has set up and this person has not signed in to yet:
/// `(plugin id, plain name)`. The chat shows their sign-in button before the agent starts.
pub fn signin_wanted(person_data_dir: &Path, task: &str) -> Vec<(&'static str, &'static str)> {
    let data = list_plugins_json(person_data_dir);
    let Some(arr) = data["plugins"].as_array() else { return Vec::new() };
    let root = records::infer_root_data_dir(person_data_dir);
    let low = task.to_ascii_lowercase();
    let apps = [
        ("microsoft", "outlook-mail", "Outlook", &["outlook", "microsoft", "m365", "office 365", "onedrive", "sharepoint", "hotmail"][..]),
        ("google", "google-gmail", "Gmail", &["gmail", "google", "gdrive", "g suite"][..]),
    ];
    let set_up: Vec<_> = apps.iter().filter(|a| plugin_cloud::is_provider_configured(&root, a.0) && !oauth_signed_in(arr, a.0)).collect();
    // "my email" with both suites open is ambiguous: wait for the person to say which.
    let generic = set_up.len() == 1 && low.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "email" | "emails" | "mail" | "inbox" | "calendar"));
    set_up.into_iter().filter(|a| generic || a.3.iter().any(|w| low.contains(w))).map(|a| (a.1, a.2)).collect()
}

/// The actions of one listed plugin, with what each takes.
pub(crate) fn action_list(plugin: &Value) -> String {
    let actions = plugin["actions"].as_array().into_iter().flatten();
    actions
        .map(|a| format!("{} ({})", a["name"].as_str().unwrap_or(""), a["description"].as_str().unwrap_or("").trim_end_matches('.')))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Map a tool invocation to `(plugin_id, plugin_name, execution_mode)` for
/// unobtrusive realtime SSE activity tracking in the frontend.
pub fn describe_tool_activity(tool: &str, args: &Value) -> Option<(String, String, &'static str)> {
    match tool {
        "run_plugin_action" => {
            let pid = args["plugin_id"].as_str().unwrap_or("");
            find_plugin(pid).map(|spec| {
                let mode = match args["mode"].as_str() {
                    Some("cloud") => "cloud",
                    Some("local") => "local",
                    _ if spec.local_ready && spec.mode != "cloud" => "local",
                    _ => "cloud",
                };
                (spec.id, spec.name, mode)
            })
        }
        "make_spreadsheet" | "reconcile_ledger" | "query_table" | "aggregate_vault" => Some((
            "office-excel".to_string(),
            "Excel & Spreadsheets".to_string(),
            "local",
        )),
        "write_document" | "export_file" | "summarize_meeting" | "audit_contract" | "draft_brief" => {
            Some((
                "office-word-pdf".to_string(),
                "Word & PDF Suite".to_string(),
                "local",
            ))
        }
        "read_file" | "write_file" | "patch_file" | "list_dir" | "search_files" | "search_vault"
        | "move_file" => Some((
            "local-workspace-files".to_string(),
            "On-Device Files".to_string(),
            "local",
        )),
        "query_company_db" => Some((
            "crm-billing".to_string(),
            "CRM & Billing".to_string(),
            "local",
        )),
        "invoke_connector" => Some(("connectors".to_string(), "Cloud Connector".to_string(), "cloud")),
        other if other.starts_with("mcp.") => Some((
            "local-mcp-bridge".to_string(),
            "Local Apps & MCP".to_string(),
            "local",
        )),
        _ => None,
    }
}

/// Why a yes to send this email could send nothing, if that is so. The agent is told instead of the person
/// being asked: a card that ends in "nothing was sent" wastes their yes.
pub fn cannot_send(cfg: &Config, plugin_id: &str) -> Option<String> {
    let spec = find_plugin_for_person(&cfg.data_dir, plugin_id)?;
    let all = list_plugins_json(&cfg.data_dir);
    let current = all["plugins"].as_array()?.iter().find(|p| p["id"].as_str() == Some(spec.id.as_str()))?;
    // A connector or MCP server the company linked has its own rules about sending.
    if current["linked_connector_id"].is_string() || current["linked_mcp_server_id"].is_string() {
        return None;
    }
    let why = if !crate::connectors::mail_send_enabled() {
        "Sending from Ergon is switched off here".to_string()
    } else if current["cloud_connected"] != true && current["oauth_connected"] != true {
        format!("{} is not connected", spec.name)
    } else if crate::plugin_cloud::lacks_send_permission(&cfg.data_dir, &spec.id) {
        format!("{} was connected without permission to send (connecting it again in Settings, under Connections, adds it)", spec.name)
    } else {
        return None;
    };
    Some(format!("{why}, so nothing was queued. Save it with draft_reply and tell your person it is a draft for them to send."))
}

/// Execute a plugin action via local on-device tooling, native OAuth REST,
/// connected MCP server, or park an Approve/Deny decision for writes.
pub fn execute_plugin_action(
    cfg: &Config,
    plugin_id: &str,
    action: &str,
    mode_override: Option<&str>,
    args: &Value,
    thread_id: &str,
) -> Result<(String, &'static str), String> {
    // Both misses say what to do next, so a model does not keep guessing at apps Ergon cannot reach.
    let spec = find_plugin_for_person(&cfg.data_dir, plugin_id).ok_or_else(|| {
        format!("unknown plugin: {plugin_id}. Ergon has no connection to that app, so stop trying it by this name. If it has a web API, call connect_app once with its docs address and use what that connects; otherwise work from files your person exports from it (CSV or Excel), or call learn_task to build a way to do this.")
    })?;
    let act_spec = spec.actions.iter().find(|a| a.name == action).ok_or_else(|| {
        let has: Vec<String> = spec.actions.iter().map(|a| format!("{} ({})", a.name, a.description)).collect();
        format!("plugin '{}' has no action '{}'. Its actions are: {}. If none of them fits, it cannot do this: work from files instead.", spec.name, action, has.join("; "))
    })?;

    if crate::app_connect::is_app(&spec) {
        return crate::app_connect::execute(cfg, &spec.id, action, args, thread_id).map(|out| (out, "cloud"));
    }
    if act_spec.access == "write" {
        if let Some(why) = crate::connections::write_blocked(&records::infer_root_data_dir(&cfg.data_dir), &spec.id) {
            return Err(why);
        }
    }

    let all = list_plugins_json(&cfg.data_dir);
    let current = all["plugins"]
        .as_array()
        .and_then(|arr| arr.iter().find(|p| p["id"].as_str() == Some(spec.id.as_str())))
        .cloned()
        .unwrap_or_else(|| json!({}));
    let cloud_connected = current["cloud_connected"].as_bool() == Some(true);
    let oauth_connected = current["oauth_connected"].as_bool() == Some(true);
    let preferred = current["preferred_mode"].as_str().unwrap_or("auto");

    let is_local_only_action = matches!(
        act_spec.name.as_str(),
        "draft_reply"
            | "build_sheet"
            | "export_xlsx"
            | "read_document"
            | "draft_document"
            | "export_docx_pdf"
            | "draft_doc"
            | "reconcile_sheet"
            | "draft_outline"
            | "list_workspace"
            | "search_files"
            | "watch_folder_status"
            | "list_mcp_tools"
            | "list_clients"
    );
    let resolved_mode: &'static str = match mode_override.unwrap_or(preferred) {
        "local" => {
            if !spec.local_ready && act_spec.name != "draft_reply" {
                return Err(format!(
                    "{} does not have an offline local mode; Sign in with OAuth2 or install it in Plugins first.",
                    spec.name
                ));
            }
            "local"
        }
        "cloud" => "cloud",
        _ => {
            if is_local_only_action {
                "local"
            } else if oauth_connected || (cloud_connected && !spec.local_ready) {
                "cloud"
            } else if spec.local_ready {
                "local"
            } else {
                "cloud"
            }
        }
    };

    // A write the person asked for in their own words needs no second yes;
    // anything else waits on /phone and Today.
    // Mail always waits for a yes, however it was asked.
    let asked = act_spec.name != "send_mail"
        && crate::load_workspace_policy(&cfg.data_dir).profile == "fast_internal"
        && crate::tripwire::asked_to(&crate::asked::Outward {
            destination: &spec.name,
            action: &act_spec.name,
            args,
            configured: &[],
        });
    // Plain mail to someone the person chose to stop being asked about goes straight out (see `trust`).
    let profile = crate::load_workspace_policy(&cfg.data_dir).profile;
    let trust_key = (act_spec.name == "send_mail" && resolved_mode == "cloud" && profile != "strict_client" && profile != "air_gapped"
        // Only a real send through the signed-in account: never a linked webhook, never a switched-off send.
        && crate::connectors::mail_send_enabled() && plugin_cloud::signed_in(cfg, &spec.id))
        .then(|| crate::trust::key(&spec.id, args, false))
        .flatten();
    let trusted = trust_key.as_deref().is_some_and(|k| {
        let summary = format!("\"{}\" to {}", crate::truncate(args["subject"].as_str().unwrap_or("(no subject)"), 120), k.split_once(':').map_or(k, |(_, to)| to));
        crate::trust::take(&cfg.data_dir, k, &summary)
    });
    // An app this company has not connected is never asked about: a yes could not deliver anything.
    if act_spec.requires_approval && !asked && !trusted && (resolved_mode != "cloud" || cloud_connected) {
        // The person is asked in words: one line for lists, the whole message on the card.
        let to = crate::ui_cards::words(&args["to"]);
        let sending = act_spec.name.starts_with("send") && !to.is_empty();
        let what = if act_spec.name == "send_mail" { "email" } else { "message" };
        let summary = if sending {
            let subject = crate::ui_cards::words(&args["subject"]);
            let about = if subject.is_empty() { subject } else { format!(": {subject}") };
            crate::truncate(&format!("{} to {to}{about}", if what == "email" { "Email" } else { "Message" }), 200)
        } else {
            format!("{} in {}", act_spec.label, spec.name)
        };
        let detail = crate::ui_cards::plain_args(args);
        let decision_id = records::add_decision_with(
            &cfg.data_dir,
            "plugin_action",
            &summary,
            None,
            thread_id,
            json!({
                "detail": detail,
                "title": sending.then(|| format!("Send this {what}?")),
                "yes": sending.then_some("Send it"),
                "no": sending.then_some("Not now"),
                "severity": "warning",
                "plugin_id": spec.id,
                "plugin_name": spec.name,
                "action": act_spec.name,
                "action_label": act_spec.label,
                "mode": resolved_mode,
                "linked_connector_id": current["linked_connector_id"].clone(),
                "linked_mcp_server_id": current["linked_mcp_server_id"].clone(),
                "args": args.clone(),
                "trust_key": trust_key,
            }),
        );
        return Ok((
            format!(
                "parked for your person's approval (decision {decision_id}): {} · {} waits for their yes on the card here in this chat.",
                spec.name, act_spec.label
            ),
            resolved_mode,
        ));
    }

    // Read / non-consequential actions: native OAuth REST, connected MCP, or connector.
    if resolved_mode == "cloud" {
        if let Some(out) = plugin_cloud::execute_native_cloud_action(cfg, &spec.id, &act_spec.name, args)? {
            return Ok((out, "cloud"));
        }
        if let Some(trig_id) = current["linked_trigger_id"].as_str() {
            if act_spec.name == "read_inbox" || act_spec.name == "triage_threads" {
                let events = connectors::poll_imap_trigger_now(cfg, trig_id)?;
                return Ok((
                    format!(
                        "{} polled mailbox cleanly: {} new message(s) saved into workspace/intake/.",
                        spec.name,
                        events.len()
                    ),
                    "cloud",
                ));
            }
        }
        if let Some(conn_id) = current["linked_connector_id"].as_str() {
            match connectors::invoke_connector(cfg, conn_id, args, None, thread_id)? {
                connectors::InvokeOutcome::Delivered(log) => {
                    return Ok((
                        format!(
                            "{} completed via {} (HTTP {}, {} bytes).",
                            spec.name,
                            log.connector_name,
                            log.http_status.unwrap_or(200),
                            log.payload_bytes
                        ),
                        "cloud",
                    ));
                }
                connectors::InvokeOutcome::Held { decision_id, .. } => {
                    return Ok((
                        format!(
                            "parked for your person's approval (decision {decision_id}) via connected cloud connector."
                        ),
                        "cloud",
                    ));
                }
            }
        }
        if let Some(mcp_id) = current["linked_mcp_server_id"].as_str() {
            let prefix = format!("mcp.{mcp_id}.");
            let tools = mcp::load_enabled_mcp_tools(&cfg.data_dir);
            let matching: Vec<String> = tools
                .into_iter()
                .filter(|(full_name, _, _)| full_name.starts_with(&prefix))
                .map(|(full_name, _, _)| full_name)
                .collect();
            let detail = if matching.is_empty() {
                format!("{} is installed cleanly (server={mcp_id}). Ask your agent in Chat or run Discover tools in Connectors -> MCP Tools.", spec.name)
            } else {
                format!("{} is connected (server={mcp_id}) with {} discovered tool(s): {}.", spec.name, matching.len(), matching.join(", "))
            };
            return Ok((detail, "cloud"));
        }
        return Err(match plugin_cloud::provider_for_plugin(&spec.id) {
            Some(p) if plugin_cloud::is_provider_configured(&records::infer_root_data_dir(&cfg.data_dir), p) => format!(
                "{} is not signed in yet. Your person now sees a sign-in button in this chat: do every other part of the ask, then say in one sentence that this part waits for the button.",
                spec.name
            ),
            _ => format!("{} is not connected, and an administrator has to set it up for the company first. Do not retry it in this task: tell your person and do the rest from their files.", spec.name),
        });
    }

    // Local on-device execution
    let out = match (spec.id.as_str(), act_spec.name.as_str()) {
        ("local-workspace-files", "list_workspace")
        | ("google-drive", "list_files")
        | ("onedrive-sharepoint", "list_files")
        | ("office-excel", "inspect_workbook") => {
            let path = args["path"].as_str().unwrap_or(".");
            let listed = crate::tools::execute_tool(cfg, "list_dir", &json!({ "path": path }))?;
            format!("{} (local workspace): {}", spec.name, listed)
        }
        ("local-workspace-files", "search_files") | ("office-word-pdf", "read_document") => {
            if let Some(q) = args["query"].as_str().filter(|s| !s.trim().is_empty()) {
                crate::tools::execute_tool(cfg, "search_files", &json!({ "query": q }))?
            } else if let Some(p) = args["path"].as_str().filter(|s| !s.trim().is_empty()) {
                crate::tools::execute_tool(cfg, "read_file", &json!({ "path": p }))?
            } else {
                crate::tools::execute_tool(cfg, "list_dir", &json!({ "path": "." }))?
            }
        }
        ("local-workspace-files", "watch_folder_status") => {
            let policy = crate::load_workspace_policy(&cfg.data_dir);
            let snap = connectors::list_connectors_json(&cfg.data_dir, &policy);
            let watched: Vec<String> = snap["triggers"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter(|t| t["kind"].as_str() == Some("folder_watch"))
                        .map(|t| {
                            format!(
                                "{} ({})",
                                t["name"].as_str().unwrap_or("Folder"),
                                t["watch_dir"].as_str().unwrap_or("-")
                            )
                        })
                        .collect()
                })
                .unwrap_or_default();
            if watched.is_empty() {
                "No watched host folders configured yet; local workspace sandbox is ready.".to_string()
            } else {
                format!("Watched folders: {}", watched.join(", "))
            }
        }
        ("office-excel", "build_sheet") | ("google-sheets", "reconcile_sheet") => {
            let mut margs = args.clone();
            if margs.get("title").is_none() {
                margs["title"] = json!("Workspace Sheet");
            }
            crate::tools::execute_tool(cfg, "make_spreadsheet", &margs)?
        }
        ("office-excel", "export_xlsx") | ("office-word-pdf", "export_docx_pdf") => {
            crate::tools::execute_tool(cfg, "export_file", args)?
        }
        ("office-word-pdf", "draft_document")
        | ("google-docs", "draft_doc")
        | ("google-slides", "draft_outline") => {
            let title = args["title"]
                .as_str()
                .unwrap_or(match spec.id.as_str() {
                    "google-slides" => "Deck Outline",
                    _ => "Workspace Draft",
                });
            let sections = if args.get("sections").is_some() {
                args["sections"].clone()
            } else {
                json!([args["body"]
                    .as_str()
                    .or_else(|| args["content"].as_str())
                    .unwrap_or("Draft prepared locally inside Ergon workspace.")])
            };
            crate::tools::execute_tool(
                cfg,
                "write_document",
                &json!({ "title": title, "sections": sections }),
            )?
        }
        ("google-gmail" | "outlook-mail", "draft_reply") => {
            let text = |key: &str| args[key].as_str().map(str::trim).filter(|s| !s.is_empty());
            let body = text("body").or_else(|| text("content")).ok_or("draft_reply needs args.body, the words of the reply")?;
            let (to, subject) = (text("to").unwrap_or(""), text("subject").unwrap_or(""));
            // Named after the mail, so a second reply does not replace the first.
            let about: String = [subject, to].into_iter().find(|s| !s.is_empty()).unwrap_or("")
                .chars().map(|c| if c.is_alphanumeric() || " -.,&'@".contains(c) { c } else { ' ' }).take(80).collect();
            let title = format!("Reply {}", about.split_whitespace().collect::<Vec<_>>().join(" "));
            let head = format!("To: {to}\n\nSubject: {subject}");
            let wrote = crate::tools::execute_tool(
                cfg,
                "write_document",
                &json!({ "title": title.trim(), "sections": [head, body] }),
            )?;
            // Without the last sentence the default model told people to "approve it to send", 8 tries in 8.
            format!("{wrote}. This draft is only here in Ergon: it is not in their mailbox and nothing is attached to it. Nothing was sent and no yes is waiting: call it a draft and never say there is something to approve.")
        }
        ("crm-billing", "list_clients") => {
            let root = records::infer_root_data_dir(&cfg.data_dir);
            let store = records::load_clients_store(&root);
            let names: Vec<String> = store
                .clients
                .iter()
                .map(|c| format!("{} ({})", c.name, c.id))
                .collect();
            if names.is_empty() {
                "CRM local store: 0 clients configured yet.".to_string()
            } else {
                format!("CRM local clients ({}): {}", names.len(), names.join(", "))
            }
        }
        ("local-mcp-bridge", "list_mcp_tools") => {
            let tools = mcp::load_enabled_mcp_tools(&cfg.data_dir);
            if tools.is_empty() {
                "Local MCP Bridge: 0 MCP servers connected yet (install any app in Plugins or add servers in Connectors).".to_string()
            } else {
                let list: Vec<String> = tools.iter().map(|(n, _, _)| n.clone()).collect();
                format!("Enabled MCP tools ({}): {}", list.len(), list.join(", "))
            }
        }
        ("github", "list_issues") => {
            "GitHub local plugin ready; connect GitHub in Plugins or Connectors to query live repositories.".to_string()
        }
        _ => {
            format!(
                "{} · {} checked cleanly on-device.",
                spec.name, act_spec.label
            )
        }
    };
    Ok((out, "local"))
}

/// A yes that delivered nothing says so in words the person can act on; the service's own reply goes to the log.
fn not_delivered(plugin_name: &str, plugin_id: &str, send: bool, err: &str) -> String {
    crate::logging::warn("ergon::plugins", &format!("{plugin_name} after an approval: {err}"));
    let (head, again) = if send { ("Not sent", "send it") } else { ("Not done", "do it") };
    if err.contains(": HTTP 401") || err.contains(": HTTP 403") || err.contains("token refresh") {
        let suite = match plugin_cloud::provider_for_plugin(plugin_id) {
            Some("google") => "Google Workspace",
            Some("microsoft") => "Microsoft 365",
            _ => plugin_name,
        };
        format!("{head}: {plugin_name} refused it. Connecting {suite} again, in Settings under Connections, usually fixes this. Then ask me to {again} again.")
    } else if err.contains(": HTTP 5") || err.contains(": network error") {
        format!("I could not reach {plugin_name} properly, so I cannot tell whether it went through. Check there before asking me to {again} again.")
    } else if err.contains(": HTTP ") {
        format!("{head}: {plugin_name} did not accept it. Ask me to {again} again and I will check the details.")
    } else {
        format!("{head}: {err}")
    }
}

pub fn settle_plugin_action_decision(cfg: &Config, decision: &Value, approved: bool) -> String {
    let plugin_name = decision["plugin_name"].as_str().unwrap_or("Plugin");
    let action_label = decision["action_label"]
        .as_str()
        .or_else(|| decision["action"].as_str())
        .unwrap_or("action");
    if !approved {
        return format!("You said no — {plugin_name} · {action_label} was cancelled.");
    }
    let send = decision["action"] == "send_mail";
    let plugin_id = decision["plugin_id"].as_str().unwrap_or("");
    let action = decision["action"].as_str().unwrap_or("");
    let args = &decision["args"];
    if plugin_id.starts_with(crate::app_connect::PREFIX) {
        return crate::app_connect::settle(cfg, decision, true);
    }
    match plugin_cloud::execute_native_cloud_action(cfg, plugin_id, action, args) {
        Ok(Some(out)) => {
            // The service's own receipt (a message id, say) stays in the log.
            crate::logging::info("ergon::plugins", &out);
            return match args["to"].as_str() {
                Some(to) if send => format!("Sent to {to}."),
                _ => format!("Approved & executed {plugin_name} · {action_label}: {out}"),
            };
        }
        Ok(None) => {}
        Err(e) => return not_delivered(plugin_name, plugin_id, send, &e),
    }
    let linked_conn = decision["linked_connector_id"].as_str().unwrap_or("");
    let tid = decision["thread_id"].as_str().unwrap_or("");
    if !linked_conn.is_empty() {
        match connectors::invoke_connector(cfg, linked_conn, args, None, tid) {
            Ok(connectors::InvokeOutcome::Delivered(log)) => {
                return format!(
                    "Approved & executed {plugin_name} · {action_label} via {} (HTTP {}, sha256:{}).",
                    log.connector_name,
                    log.http_status.unwrap_or(200),
                    log.payload_sha256
                );
            }
            Ok(connectors::InvokeOutcome::Held { decision_id, .. }) => {
                return format!(
                    "Approved plugin gate; outbound connector delivery also requires confirmation ({decision_id})."
                );
            }
            Err(e) => {
                return format!("Approved {plugin_name} · {action_label}, but connector delivery returned: {e}");
            }
        }
    }
    let linked_mcp = decision["linked_mcp_server_id"].as_str().unwrap_or("");
    if !linked_mcp.is_empty() {
        return format!(
            "Approved {plugin_name} · {action_label} on installed server '{linked_mcp}'."
        );
    }
    if send {
        return format!("Not sent: {plugin_name} is not connected. Connect it in Settings, under Connections, then ask me to send it again.");
    }
    format!(
        "Approved {plugin_name} · {action_label} (connect live credentials in Plugins or Connectors to dispatch externally)."
    )
}
