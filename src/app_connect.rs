//! Connect any web app from its own docs. The agent reads an app's OpenAPI file (or its docs page, then writes the
//! calls itself) with `connect_app`; the connection is saved with no secrets and then runs through
//! `run_plugin_action` like every other app: reads at once, anything that changes data only after a yes.
//! A key lives in the signing person's vault and is sent to the app's address and nowhere else.
//! Saved under `<root>/app_connections/` when an administrator made it (the whole company uses it), otherwise
//! under the person's own folder.

use crate::auth::url_encode_component;
use crate::contracts::WizardField;
use crate::plugin_cloud;
use crate::plugin_registry::{DynamicPluginSpec, PluginActionSpec};
use crate::{records, secret_store, tripwire, Config};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const PREFIX: &str = "app-";
const SOURCE: &str = "app_spec";
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const AUTHS: [&str; 6] = ["none", "bearer", "header", "query", "basic", "oauth2_client_credentials"];
const MAX_OPS: usize = 60;
const SHOWN_CHARS: usize = 10_000;
const LINKS: [&str; 10] = ["next", "next_url", "next_page_url", "nextLink", "@odata.nextLink", "links.next", "_links.next.href", "paging.next.link", "paging.next", "meta.next"];
const CURSORS: [&str; 10] = ["next_cursor", "nextCursor", "next_page_token", "nextPageToken", "next_token", "meta.next_cursor", "pagination.next_cursor", "response_metadata.next_cursor", "paging.cursors.after", "cursor.next"];
const CURSOR_PARAMS: [&str; 9] = ["cursor", "page_token", "pageToken", "next_cursor", "next_token", "after", "starting_after", "continuation", "page_cursor"];

static TOKENS: Mutex<Option<HashMap<String, (String, u64)>>> = Mutex::new(None);
/// The docs pages the agent has been handed this run, per app (data folder|app): calls are written from them, never from memory.
static DOCS_SEEN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

// ---- saved connections ------------------------------------------------------------------------------------

fn dir(base: &Path) -> PathBuf {
    base.join("app_connections")
}

/// Every saved connection this person can use, with the file it lives in: the company's first, then their own.
fn load_all(person_dir: &Path) -> Vec<(PathBuf, Value)> {
    let root = records::infer_root_data_dir(person_dir);
    let mut out: Vec<(PathBuf, Value)> = Vec::new();
    for base in [root.as_path(), person_dir] {
        let Ok(rd) = std::fs::read_dir(dir(base)) else { continue };
        let mut files: Vec<PathBuf> = rd.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
        files.sort();
        for p in files {
            let spec = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
            if let Some(spec) = spec.filter(|s| s["app"].as_str().is_some_and(|a| !out.iter().any(|(_, o)| o["app"] == a))) {
                out.push((p, spec));
            }
        }
    }
    out
}

fn lookup(person_dir: &Path, plugin_id: &str) -> Result<(String, Value), String> {
    let slug = plugin_id.strip_prefix(PREFIX).unwrap_or(plugin_id);
    load_all(person_dir).into_iter().map(|(_, s)| s).find(|s| s["app"] == slug).map(|s| (slug.to_string(), s)).ok_or_else(|| format!("no connected app '{slug}'"))
}

fn save(base: &Path, spec: &Value) -> Result<(), String> {
    let slug = spec["app"].as_str().unwrap_or("app");
    std::fs::create_dir_all(dir(base)).map_err(|e| format!("save app connection: {e}"))?;
    crate::tools::atomic_write_bytes_with_mode(&dir(base).join(format!("{slug}.json")), serde_json::to_string_pretty(spec).unwrap_or_default().as_bytes(), Some(0o600)).map_err(|e| format!("save app connection: {e}"))
}

fn is_read(op: &Value) -> bool {
    matches!(op["method"].as_str(), Some("GET" | "HEAD"))
}

fn params_of(op: &Value) -> impl Iterator<Item = &Value> {
    op["params"].as_array().into_iter().flatten()
}

fn args_doc(op: &Value) -> String {
    let list: Vec<String> = params_of(op).map(|p| format!("{}{}", p["name"].as_str().unwrap_or(""), if p["required"] == true { "*" } else { "" })).collect();
    if list.is_empty() { "none".to_string() } else { list.join(", ") }
}

/// The saved connections as plugins, so `list_plugins`, `run_plugin_action` and the sign-in card work for them.
/// Anything that changes data is offered only once one read call has worked.
pub fn plugin_specs(person_dir: &Path) -> Vec<DynamicPluginSpec> {
    load_all(person_dir).iter().map(|(_, v)| {
        let tested = v["checked_ms"].as_u64().unwrap_or(0) > 0;
        let name = v["name"].as_str().unwrap_or("App").to_string();
        let actions = v["operations"].as_array().into_iter().flatten().filter(|o| tested || is_read(o)).map(|o| {
            let summary = o["summary"].as_str().unwrap_or("").trim_end_matches('.');
            PluginActionSpec {
                name: o["name"].as_str().unwrap_or("").to_string(),
                label: if summary.is_empty() { o["name"].as_str().unwrap_or("").replace('_', " ") } else { summary.to_string() },
                description: format!("{summary}{}Args: {}", if summary.is_empty() { "" } else { ". " }, args_doc(o)),
                access: if is_read(o) { "read" } else { "write" }.to_string(),
                requires_approval: !is_read(o),
            }
        }).collect();
        DynamicPluginSpec {
            id: format!("{PREFIX}{}", v["app"].as_str().unwrap_or("")),
            suite: "business".to_string(),
            suite_label: "Business Apps".to_string(),
            name,
            tagline: "Connected from its own docs".to_string(),
            description: if tested { "Connected from its own docs and tested. Changes wait for a yes.".to_string() } else { "Connected from its own docs, not tested yet: changes appear after one read works.".to_string() },
            mode: "cloud".to_string(),
            transport: "rest_spec".to_string(),
            local_ready: false,
            default_enabled: true,
            version: "1".to_string(),
            source: SOURCE.to_string(),
            actions,
            connect_preset: None,
            install_spec: None,
            website_url: v["docs"].as_str().map(str::to_string),
            repository_url: None,
        }
    }).collect()
}

/// What a person calls the app: its name, from the saved connection.
pub fn display_name(person_dir: &Path, plugin_id: &str) -> Option<String> {
    lookup(person_dir, plugin_id).ok().and_then(|(_, s)| s["name"].as_str().map(str::to_string))
}

pub fn is_app(spec: &DynamicPluginSpec) -> bool {
    spec.source == SOURCE
}

// ---- signing in -------------------------------------------------------------------------------------------

/// (field, label, secret, required) the person fills in once, by the kind of sign-in.
fn fields_for(auth: &Value) -> Vec<(&'static str, &'static str, bool, bool)> {
    match auth["type"].as_str().unwrap_or("none") {
        "none" => vec![],
        "basic" => vec![("username", "Username or key", false, true), ("password", "Password or secret", true, false)],
        "oauth2_client_credentials" => vec![("client_id", "Client ID", false, true), ("client_secret", "Client secret", true, true)],
        _ => vec![("api_key", "API key", true, true)],
    }
}

fn vault_key(slug: &str, field: &str) -> String {
    format!("plugin:{PREFIX}{slug}:{field}")
}

/// A key is only good for the address it was typed for: if the connection later points somewhere else, it is not used there.
fn secret(person_dir: &Path, slug: &str, field: &str) -> Option<String> {
    let typed_for = secret_store::get_secret(person_dir, &vault_key(slug, "_address")).ok().flatten();
    let now = lookup(person_dir, slug).ok().map(|(_, s)| host_of(s["base_url"].as_str().unwrap_or("")));
    if typed_for.is_none() || typed_for != now {
        return None;
    }
    secret_store::get_secret(person_dir, &vault_key(slug, field)).ok().flatten().filter(|s| !s.trim().is_empty())
}

/// Called when the sign-in card saves a key: remembers which address it was typed for.
pub fn bind_to_address(person_dir: &Path, plugin_id: &str) {
    if let Ok((slug, s)) = lookup(person_dir, plugin_id) {
        let _ = secret_store::set_secret(person_dir, &vault_key(&slug, "_address"), &host_of(s["base_url"].as_str().unwrap_or("")));
    }
}

pub fn signed_in(person_dir: &Path, plugin_id: &str) -> bool {
    lookup(person_dir, plugin_id).is_ok_and(|(slug, s)| fields_for(&s["auth"]).iter().all(|(f, _, _, required)| !required || secret(person_dir, &slug, f).is_some()))
}

fn host_of(base_url: &str) -> String {
    base_url.split("://").nth(1).unwrap_or(base_url).split('/').next().unwrap_or("").to_string()
}

/// The fields of the sign-in card for a connected app: what to ask, and where the key will be sent.
pub fn wizard_fields(person_dir: &Path, plugin_id: &str) -> Option<Vec<WizardField>> {
    let (_, s) = lookup(person_dir, plugin_id).ok()?;
    let host = host_of(s["base_url"].as_str().unwrap_or(""));
    Some(fields_for(&s["auth"]).into_iter().map(|(name, label, is_secret, required)| WizardField {
        name: name.to_string(),
        label: format!("{label} (sent only to {host})"),
        kind: if is_secret { "secret" } else { "text" }.to_string(),
        required,
        placeholder: None,
    }).collect())
}

// ---- reading docs -----------------------------------------------------------------------------------------

fn fetch_raw(url: &str) -> Result<String, String> {
    tripwire::check_egress(url, "fetch")?;
    let resp = tripwire::guarded_agent(std::time::Duration::from_secs(20))
        .get(url)
        .set("Accept", "application/json, text/html;q=0.8, */*;q=0.5")
        .set("User-Agent", concat!("ergon/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| tripwire::explain_fetch_error(url, &e))?;
    resp.into_string().map_err(|e| format!("read {url} failed: {e}"))
}

fn origin(url: &str) -> String {
    let mut parts = url.splitn(4, '/');
    format!("{}//{}", parts.next().unwrap_or(""), parts.nth(1).unwrap_or(""))
}

fn is_openapi(v: &Value) -> bool {
    v.get("openapi").is_some() || v.get("swagger").is_some()
}

/// The OpenAPI file behind a docs address: the address itself, a link on the page, or a well-known path.
fn find_openapi(docs: &str) -> Option<(Value, String)> {
    let first = fetch_raw(docs).ok();
    if let Some(v) = first.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(is_openapi) {
        return Some((v, docs.to_string()));
    }
    let o = origin(docs);
    let mut candidates: Vec<String> = Vec::new();
    for part in first.as_deref().unwrap_or("").split(['"', '\'']) {
        let low = part.to_ascii_lowercase();
        if low.ends_with(".json") && (low.contains("openapi") || low.contains("swagger")) && !part.contains(char::is_whitespace) {
            candidates.push(if part.starts_with("http") { part.to_string() } else if part.starts_with('/') { format!("{o}{part}") } else { format!("{}/{part}", docs.rsplit_once('/').map_or(docs, |h| h.0)) });
        }
    }
    candidates.extend(["/openapi.json", "/swagger.json", "/v3/api-docs"].map(|p| format!("{o}{p}")));
    candidates.into_iter().take(8).find_map(|u| fetch_raw(&u).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).filter(is_openapi).map(|v| (v, u)))
}

fn deref<'a>(doc: &'a Value, v: &'a Value) -> &'a Value {
    let mut cur = v;
    for _ in 0..5 {
        match cur["$ref"].as_str().and_then(|r| r.strip_prefix('#')).and_then(|p| doc.pointer(p)) {
            Some(next) => cur = next,
            None => break,
        }
    }
    cur
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 && !out.ends_with('_') {
            out.push('_');
        }
        out.push(if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' });
    }
    let parts: Vec<&str> = out.split('_').filter(|p| !p.is_empty()).collect();
    parts.join("_").chars().take(40).collect()
}

fn auth_from(doc: &Value) -> Result<Value, String> {
    let schemes = doc.pointer("/components/securitySchemes").or_else(|| doc.get("securityDefinitions")).and_then(Value::as_object);
    let Some(schemes) = schemes.filter(|s| !s.is_empty()) else { return Ok(json!({"type": "none"})) };
    let named: Vec<&String> = doc["security"].as_array().into_iter().flatten().filter_map(Value::as_object).flat_map(|o| o.keys()).collect();
    let order = named.into_iter().chain(schemes.keys());
    let mut why = String::new();
    for name in order {
        let s = deref(doc, &schemes[name]);
        let found = match (s["type"].as_str().unwrap_or(""), s["scheme"].as_str().unwrap_or("").to_ascii_lowercase().as_str(), s["in"].as_str().unwrap_or("")) {
            ("http", "bearer", _) => Some(json!({"type": "bearer"})),
            ("http", "basic", _) | ("basic", ..) => Some(json!({"type": "basic"})),
            ("apiKey", _, "header") => Some(json!({"type": "header", "name": s["name"]})),
            ("apiKey", _, "query") => Some(json!({"type": "query", "name": s["name"]})),
            ("oauth2", ..) => {
                let flow = s.pointer("/flows/clientCredentials").or_else(|| (s["flow"] == "application").then_some(s));
                match flow.and_then(|f| f["tokenUrl"].as_str()) {
                    Some(t) => Some(json!({"type": "oauth2_client_credentials", "token_url": t})),
                    None => { why = "it signs people in through a browser page (OAuth) that only its own developer app can start".to_string(); None }
                }
            }
            _ => None,
        };
        if let Some(a) = found {
            return Ok(a);
        }
    }
    Err(format!("Ergon cannot sign in to this app from its docs: {}. If it also offers an API key or a client id and secret, tell your person to get one and connect again.", if why.is_empty() { "its sign-in is not one Ergon supports".to_string() } else { why }))
}

fn base_from(doc: &Value, docs_url: &str) -> Result<String, String> {
    let url = if let Some(first) = doc["servers"].get(0) {
        let mut u = first["url"].as_str().unwrap_or("").to_string();
        for (k, v) in first["variables"].as_object().into_iter().flatten() {
            u = u.replace(&format!("{{{k}}}"), v["default"].as_str().unwrap_or(""));
        }
        if u.starts_with('/') { format!("{}{u}", origin(docs_url)) } else { u }
    } else if let Some(host) = doc["host"].as_str() {
        let scheme = doc["schemes"].as_array().and_then(|s| s.iter().find_map(|x| x.as_str().filter(|x| *x == "https"))).or_else(|| doc["schemes"][0].as_str()).unwrap_or("https");
        format!("{scheme}://{host}{}", doc["basePath"].as_str().unwrap_or(""))
    } else {
        origin(docs_url)
    };
    Ok(url.trim_end_matches('/').to_string())
}

fn op_params(doc: &Value, path_item: &Value, op: &Value) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut add = |name: &str, place: &str, required: bool| {
        if !name.is_empty() && out.len() < 40 && !out.iter().any(|p| p["name"] == name) {
            out.push(json!({"name": name, "in": place, "required": required}));
        }
    };
    for p in path_item["parameters"].as_array().into_iter().flatten().chain(op["parameters"].as_array().into_iter().flatten()) {
        let p = deref(doc, p);
        match p["in"].as_str() {
            Some(place @ ("path" | "query")) => add(p["name"].as_str().unwrap_or(""), place, p["required"] == true || place == "path"),
            Some("body") => body_params(doc, &p["schema"], &mut add),
            _ => {}
        }
    }
    body_params(doc, &op["requestBody"]["content"]["application/json"]["schema"], &mut add);
    out
}

fn body_params(doc: &Value, schema: &Value, add: &mut impl FnMut(&str, &str, bool)) {
    let schema = deref(doc, schema);
    let required: Vec<&str> = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    for name in schema["properties"].as_object().into_iter().flat_map(|p| p.keys()) {
        add(name, "body", required.contains(&name.as_str()));
    }
}

/// An OpenAPI 3 or Swagger 2 file as a saved connection: reads first, then the calls that change things.
fn from_openapi(doc: &Value, docs_url: &str) -> Result<Value, String> {
    let (mut reads, mut writes): (Vec<Value>, Vec<Value>) = (vec![], vec![]);
    let mut names: Vec<String> = Vec::new();
    for (path, item) in doc["paths"].as_object().ok_or("this OpenAPI file lists no paths")? {
        for method in ["get", "post", "put", "patch", "delete"] {
            let op = &item[method];
            if !op.is_object() {
                continue;
            }
            let mut name = op["operationId"].as_str().map(snake).filter(|n| !n.is_empty()).unwrap_or_else(|| {
                let tail: Vec<String> = path.split('/').filter(|s| !s.is_empty()).map(|s| s.strip_prefix('{').map_or_else(|| snake(s), |p| format!("by_{}", snake(p.trim_end_matches('}'))))).collect();
                format!("{method}_{}", tail.join("_"))
            });
            if names.contains(&name) {
                name = format!("{name}_{}", names.len());
            }
            names.push(name.clone());
            let summary = op["summary"].as_str().or_else(|| op["description"].as_str()).unwrap_or("").lines().next().unwrap_or("").chars().take(90).collect::<String>();
            let entry = json!({"name": name, "method": method.to_ascii_uppercase(), "path": path, "summary": summary, "params": op_params(doc, item, op)});
            if method == "get" { reads.push(entry) } else { writes.push(entry) }
        }
    }
    reads.truncate(MAX_OPS * 3 / 4);
    writes.truncate(MAX_OPS - reads.len());
    reads.extend(writes);
    Ok(json!({"name": doc["info"]["title"].as_str().unwrap_or("App"), "base_url": base_from(doc, docs_url)?, "auth": auth_from(doc)?, "operations": reads}))
}

// ---- checking what the agent (or a file) says ------------------------------------------------------------

fn safe_word(s: &str) -> bool {
    !s.is_empty() && s.len() <= 60 && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-.[]".contains(c))
}

/// A connection written by the model or read from a file, cut down to what Ergon runs. Anything else is refused.
fn normalize(raw: &Value) -> Result<Value, String> {
    let base = raw["base_url"].as_str().unwrap_or("").trim().trim_end_matches('/').to_string();
    let local = base.starts_with("http://") && crate::is_loopback_url(&base);
    if !(base.starts_with("https://") || local) || base.contains(['?', '#', '@']) || base.len() > 200 {
        return Err("spec.base_url must be the app's own address, starting with https:// (no key, query or login in it)".to_string());
    }
    let mut auth = match raw["auth"].as_object() {
        Some(a) => Value::Object(a.clone()),
        None => json!({"type": "bearer"}),
    };
    let kind = auth["type"].as_str().unwrap_or("bearer").to_string();
    if !AUTHS.contains(&kind.as_str()) {
        return Err(format!("spec.auth.type must be one of {}", AUTHS.join(", ")));
    }
    if matches!(kind.as_str(), "header" | "query") && !auth["name"].as_str().is_some_and(safe_word) {
        return Err("spec.auth.name is the header or query-parameter name that carries the key".to_string());
    }
    if kind == "oauth2_client_credentials" && !auth["token_url"].as_str().is_some_and(|u| u.starts_with("https://") || (u.starts_with("http://") && crate::is_loopback_url(u))) {
        return Err("spec.auth.token_url must be the https address that hands out tokens".to_string());
    }
    auth = json!({"type": kind, "name": auth["name"], "token_url": auth["token_url"], "scope": auth["scope"], "token_auth": auth["token_auth"]});
    let mut ops: Vec<Value> = Vec::new();
    for o in raw["operations"].as_array().ok_or("spec.operations must list the calls")? {
        let name = snake(o["name"].as_str().unwrap_or(""));
        let method = o["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
        let path = o["path"].as_str().unwrap_or("");
        if name.is_empty() || !METHODS.contains(&method.as_str()) || !path.starts_with('/') || path.len() > 200 || path.contains(['?', '#']) || ops.iter().any(|x| x["name"] == name.as_str()) {
            return Err(format!("operation '{}' needs a short name, a method (GET, POST, PUT, PATCH, DELETE) and a path starting with / (no query in it)", o["name"].as_str().unwrap_or("?")));
        }
        let mut params: Vec<Value> = Vec::new();
        let mut declare = |n: &str, place: &str, required: bool| {
            if safe_word(n) && !params.iter().any(|p| p["name"] == n) {
                params.push(json!({"name": n, "in": place, "required": required}));
            }
        };
        for p in o["params"].as_array().into_iter().flatten() {
            let place = match p["in"].as_str() { Some("path") => "path", Some("body") => "body", _ => "query" };
            declare(p["name"].as_str().unwrap_or(""), place, p["required"] == true || place == "path");
        }
        for seg in path.split('{').skip(1) {
            declare(seg.split('}').next().unwrap_or(""), "path", true);
        }
        let mut op = json!({"name": name, "method": method, "path": path, "summary": o["summary"].as_str().unwrap_or("").chars().take(120).collect::<String>(), "params": params});
        for key in ["list", "page"] {
            if !o[key].is_null() {
                op[key] = o[key].clone();
            }
        }
        ops.push(op);
    }
    if ops.is_empty() || ops.len() > MAX_OPS {
        return Err(format!("spec.operations must have between 1 and {MAX_OPS} calls: keep the ones your person needs"));
    }
    let out = json!({"name": raw["name"], "base_url": base, "auth": auth, "operations": ops});
    if crate::harness_memory::contains_secret_pattern(&out.to_string()) {
        return Err("the spec holds something that looks like a key: keys come in only through the sign-in button, never in the spec".to_string());
    }
    Ok(out)
}

// ---- connect_app ------------------------------------------------------------------------------------------

fn summary_of(spec: &Value) -> String {
    let (reads, writes): (Vec<&Value>, Vec<&Value>) = spec["operations"].as_array().into_iter().flatten().partition(|o| is_read(o));
    let list = |v: &[&Value]| v.iter().map(|o| format!("{}({})", o["name"].as_str().unwrap_or(""), args_doc(o))).collect::<Vec<_>>().join(", ");
    let sign = match spec["auth"]["type"].as_str().unwrap_or("none") {
        "none" => "no key".to_string(),
        "basic" => "a username and password".to_string(),
        "oauth2_client_credentials" => "a client id and secret".to_string(),
        _ => "an API key".to_string(),
    };
    let id = format!("{PREFIX}{}", spec["app"].as_str().unwrap_or(""));
    format!(
        "Set up \"{}\" (plugin_id {id}), {}. It is not connected until a read has worked: tell your person it is set up and waiting for the key, never that it is connected. Its calls go to {} and the key is sent only there. Sign-in: {sign}. Reads: {}. {} \
         Next, call run_plugin_action {{\"plugin_id\": \"{id}\", \"action\": one of the reads, \"args\": {{...}}}} (page through a list with max_pages). If it says the app is not signed in, your person sees a sign-in button: do the rest of the ask and say that this part waits for it. Tell your person in one plain sentence who this is connected for and that you will disconnect it if they ask (connect_app with \"forget\": true).",
        spec["name"].as_str().unwrap_or(""),
        if spec["shared"] == true { "for the whole company" } else { "for you only (an administrator can connect it for everyone)" },
        spec["base_url"].as_str().unwrap_or(""),
        list(&reads),
        if writes.is_empty() { "It has no calls that change data.".to_string() } else { format!("Calls that change data ({}) appear after one read works, and each one waits for your person's yes.", list(&writes)) }
    )
}

/// What the agent is told when a docs address holds no OpenAPI file: the page itself, and how to write the calls.
fn no_openapi_help(app: &str, url: &str, page: &str) -> String {
    format!(
        "No OpenAPI file was found at {url}, so write the calls yourself from these docs and call connect_app again with {{\"app\": \"{app}\", \"spec\": {{\"base_url\": \"https://...\", \"auth\": {{\"type\": \"bearer|header|query|basic|oauth2_client_credentials\", \"name\": \"header or query-parameter name (header, query)\", \"token_url\": \"(oauth2_client_credentials)\"}}, \
         \"operations\": [{{\"name\": \"list_orders\", \"method\": \"GET\", \"path\": \"/orders/{{id}}\", \"summary\": \"...\", \"params\": [{{\"name\": \"id\", \"in\": \"path\", \"required\": true}}, {{\"name\": \"page\", \"in\": \"query\"}}]}}]}}}}. A field the docs say goes in the JSON body of a POST or PUT is a param with \"in\": \"body\". \
         Include every call the docs list, the ones that change data too (at most {MAX_OPS}): they stay hidden until one read has worked, and each then waits for a yes. Reads are GET. If a list is paged, add \"page\": {{\"style\": \"page|offset|cursor|link\", \"param\": \"...\", \"token_path\": \"...\", \"next_path\": \"...\"}} to that call. Only calls whose address is on a docs page you were handed are accepted: if a page lists names without addresses, hand me the pages that show them (connect_app {{\"app\": \"{app}\", \"docs\": \"<that page>\"}}, once per page) before sending the spec. Do not tell your person it is connected until a read has worked.\n\n--- the docs ---\n{page}"
    )
}

/// The `connect_app` tool: save a connection from an OpenAPI file or a spec the agent wrote from the docs.
pub fn connect(cfg: &Config, root: &Path, person_id: &str, args: &Value) -> Result<String, String> {
    let app = args["app"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or("connect_app needs args.app, the app's name")?;
    let slug = crate::slugify(app);
    let slug: String = slug.strip_prefix(PREFIX).unwrap_or(&slug).chars().take(40).collect::<String>().trim_end_matches('-').to_string();
    let existing = load_all(&cfg.data_dir).into_iter().find(|(_, s)| s["app"] == slug.as_str());
    if args["forget"] == true {
        let (path, old) = existing.ok_or_else(|| format!("'{app}' is not connected"))?;
        if old["author"] != person_id && !crate::desktop_control::is_caller_admin(root, person_id) {
            return Err(format!("'{app}' was connected by someone else; ask them or an administrator to disconnect it"));
        }
        std::fs::remove_file(&path).map_err(|e| format!("disconnect {app}: {e}"))?;
        for field in fields_for(&old["auth"]).iter().map(|f| f.0).chain(["_address"]) {
            let _ = secret_store::delete_secret(&cfg.data_dir, &vault_key(&slug, field));
        }
        return Ok(format!("Disconnected {}. Its saved keys on this account are gone; connect it again any time.", old["name"].as_str().unwrap_or(app)));
    }
    let docs = args["docs"].as_str().map(str::trim).filter(|s| !s.is_empty());
    let seen = format!("{}|{slug}", cfg.data_dir.display());
    let (raw, docs_url) = if args["spec"].is_object() {
        let read = DOCS_SEEN.lock().unwrap_or_else(|p| p.into_inner()).as_ref().and_then(|m| m.get(&seen).cloned());
        let Some(read) = read else {
            return Err(format!("Read {app}'s docs first: call connect_app with {{\"app\": \"{app}\", \"docs\": \"https://...\"}}, then write the calls from what that returns. Never write them from memory."));
        };
        let unseen: Vec<String> = args["spec"]["operations"].as_array().into_iter().flatten().filter_map(|o| o["path"].as_str()).map(|p| p.split('{').next().unwrap_or("").trim_end_matches('/').to_lowercase()).filter(|p| p.len() > 1 && !read.contains(p.as_str())).collect();
        if !unseen.is_empty() {
            return Err(format!("These addresses are on no docs page you were handed: {}. Hand me the page that lists them (connect_app {{\"app\": \"{app}\", \"docs\": \"<that page's address>\"}}, once per page), then send the spec again with only calls the docs show.", crate::truncate(&unseen.join(", "), 400)));
        }
        (args["spec"].clone(), docs.unwrap_or("").to_string())
    } else {
        let Some(url) = docs else {
            return existing.map(|(_, s)| summary_of(&s)).ok_or_else(|| format!("connect_app needs args.docs: the address of {app}'s OpenAPI file or API docs page. Ask your person for it, or find the app's own docs page on the web; never write the calls from memory."));
        };
        if !url.starts_with("https://") && !(url.starts_with("http://") && crate::is_loopback_url(url)) {
            return Err("args.docs must be a web address starting with https://".to_string());
        }
        match find_openapi(url) {
            Some((doc, at)) => (from_openapi(&doc, &at)?, at),
            None => {
                let page = crate::tools::fetch_url_text(url)?;
                let mut all = DOCS_SEEN.lock().unwrap_or_else(|p| p.into_inner());
                let text = all.get_or_insert_with(HashMap::new).entry(seen).or_default();
                *text = format!("{text}\n{}", page.to_lowercase()).chars().take(600_000).collect();
                return Ok(no_openapi_help(app, url, &page));
            }
        }
    };
    let mut spec = normalize(&raw)?;
    let admin = crate::desktop_control::is_caller_admin(root, person_id);
    if let Some((_, old)) = &existing {
        if old["author"] != person_id && !admin {
            return Err(format!("'{app}' is already connected by someone else; ask them or an administrator to change it"));
        }
        if old["base_url"] == spec["base_url"] {
            spec["checked_ms"] = old["checked_ms"].clone();
        }
    }
    // A company one is replaced where it lives; a new one is the company's only when an administrator made it.
    let base = match &existing {
        Some((path, _)) if path.starts_with(dir(root)) => root.to_path_buf(),
        Some(_) => cfg.data_dir.clone(),
        None if admin => root.to_path_buf(),
        None => cfg.data_dir.clone(),
    };
    spec["app"] = json!(slug);
    spec["name"] = json!(raw["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map_or_else(|| app.to_string(), |n| crate::truncate(n, 60)));
    spec["docs"] = json!(docs_url);
    spec["author"] = json!(person_id);
    spec["created_ms"] = json!(now_ms());
    spec["checked_ms"] = json!(spec["checked_ms"].as_u64().unwrap_or(0));
    spec["shared"] = json!(base == root);
    save(&base, &spec)?;
    Ok(summary_of(&spec))
}

// ---- running a call ---------------------------------------------------------------------------------------

fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    crate::import_web::at(v, path)
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(text).collect::<Vec<_>>().join(","),
        Value::Null => String::new(),
        o => o.to_string(),
    }
}

/// The address and body of a call, from the person's arguments. Unknown arguments are refused so a slip is seen.
fn build(spec: &Value, op: &Value, args: &Value) -> Result<(String, Option<Value>), String> {
    let given = args.as_object().cloned().unwrap_or_default();
    for k in given.keys() {
        if !k.starts_with('_') && !["plugin_id", "action", "mode", "max_pages", "body"].contains(&k.as_str()) && !params_of(op).any(|p| p["name"] == k.as_str()) {
            return Err(format!("'{k}' is not an argument of {}. Its arguments: {} (* is required).", op["name"].as_str().unwrap_or(""), args_doc(op)));
        }
    }
    let mut path = op["path"].as_str().unwrap_or("").to_string();
    let (mut query, mut body): (Vec<String>, Map<String, Value>) = (vec![], given.get("body").and_then(Value::as_object).cloned().unwrap_or_default());
    for p in params_of(op) {
        let name = p["name"].as_str().unwrap_or("");
        let value = given.get(name).filter(|v| !v.is_null());
        match (p["in"].as_str().unwrap_or("query"), value) {
            ("path", Some(v)) => path = path.replace(&format!("{{{name}}}"), &url_encode_component(&text(v))),
            ("query", Some(v)) => query.push(format!("{}={}", url_encode_component(name), url_encode_component(&text(v)))),
            ("body", Some(v)) => { body.insert(name.to_string(), v.clone()); }
            (_, None) if p["required"] == true && !(p["in"] == "body" && body.contains_key(name)) => return Err(format!("{} needs '{name}'. Its arguments: {} (* is required).", op["name"].as_str().unwrap_or(""), args_doc(op))),
            _ => {}
        }
    }
    let url = format!("{}{path}{}", spec["base_url"].as_str().unwrap_or(""), if query.is_empty() { String::new() } else { format!("?{}", query.join("&")) });
    Ok((url, (!is_read(op) && !body.is_empty()).then_some(Value::Object(body))))
}

fn now_ms() -> u64 {
    records::now_millis()
}

fn token_key(cfg: &Config, slug: &str) -> String {
    format!("{}|{slug}", cfg.data_dir.display())
}

fn cached_token(key: &str) -> Option<String> {
    TOKENS.lock().unwrap_or_else(|p| p.into_inner()).as_ref()?.get(key).filter(|(_, until)| *until > now_ms()).map(|(t, _)| t.clone())
}

/// A token for an app that signs in with a client id and secret; kept until it is about to run out.
fn oauth_token(cfg: &Config, slug: &str, auth: &Value, fresh: bool) -> Result<String, String> {
    let key = token_key(cfg, slug);
    if fresh {
        TOKENS.lock().unwrap_or_else(|p| p.into_inner()).as_mut().map(|c| c.remove(&key));
    } else if let Some(t) = cached_token(&key) {
        return Ok(t);
    }
    let (id, sec) = (secret(&cfg.data_dir, slug, "client_id").ok_or("no client id")?, secret(&cfg.data_dir, slug, "client_secret").ok_or("no client secret")?);
    let url = auth["token_url"].as_str().unwrap_or("");
    plugin_cloud::validate_endpoint_url(&cfg.data_dir, url, "connector")?;
    let mut req = plugin_cloud::build_http_agent(&cfg.data_dir).post(url).set("Accept", "application/json");
    let mut form: Vec<(&str, &str)> = vec![("grant_type", "client_credentials")];
    if auth["token_auth"] == "basic" {
        req = req.set("Authorization", &format!("Basic {}", tripwire::base64_encode(format!("{id}:{sec}").as_bytes())));
    } else {
        form.extend([("client_id", id.as_str()), ("client_secret", sec.as_str())]);
    }
    if let Some(scope) = auth["scope"].as_str().filter(|s| !s.is_empty()) {
        form.push(("scope", scope));
    }
    let v = plugin_cloud::read_ureq_result(req.send_form(&form), "sign-in")?;
    let token = v["access_token"].as_str().ok_or("the app's sign-in answered without an access token")?.to_string();
    let until = now_ms() + v["expires_in"].as_u64().unwrap_or(3600).saturating_sub(30) * 1000;
    TOKENS.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).insert(key, (token.clone(), until));
    Ok(token)
}

/// One call to the app, with this person's key. Whatever comes back has every key removed from it.
fn send(cfg: &Config, slug: &str, spec: &Value, method: &str, url: &str, body: Option<&Value>) -> Result<Value, String> {
    if !signed_in(&cfg.data_dir, slug) {
        return Err(format!("{} is not signed in for {}: its key was typed for another address, or none was saved yet.", spec["name"].as_str().unwrap_or("The app"), host_of(spec["base_url"].as_str().unwrap_or(""))));
    }
    let auth = &spec["auth"];
    let kind = auth["type"].as_str().unwrap_or("none");
    let mut secrets: Vec<String> = fields_for(auth).iter().filter_map(|(f, ..)| secret(&cfg.data_dir, slug, f)).collect();
    let attempt = |fresh: bool, secrets: &mut Vec<String>| -> Result<Value, String> {
        let mut url = url.to_string();
        let mut headers: Vec<(String, String)> = vec![];
        let key = |f: &str| secret(&cfg.data_dir, slug, f).unwrap_or_default();
        match kind {
            "bearer" => headers.push(("Authorization".into(), format!("Bearer {}", key("api_key")))),
            "header" => headers.push((auth["name"].as_str().unwrap_or("X-Api-Key").to_string(), key("api_key"))),
            "query" => {
                let name = auth["name"].as_str().unwrap_or("api_key");
                if !url.contains(&format!("{name}=")) {
                    url.push_str(&format!("{}{}={}", if url.contains('?') { '&' } else { '?' }, url_encode_component(name), url_encode_component(&key("api_key"))));
                }
            }
            "basic" => {
                let pair = tripwire::base64_encode(format!("{}:{}", key("username"), key("password")).as_bytes());
                secrets.push(pair.clone());
                headers.push(("Authorization".into(), format!("Basic {pair}")));
            }
            "oauth2_client_credentials" => {
                let t = oauth_token(cfg, slug, auth, fresh)?;
                secrets.push(t.clone());
                headers.push(("Authorization".into(), format!("Bearer {t}")));
            }
            _ => {}
        }
        plugin_cloud::validate_endpoint_url(&cfg.data_dir, &url, "connector")?;
        if let Some(b) = body {
            tripwire::check_egress_payload(&b.to_string(), "connector")?;
        }
        let mut req = plugin_cloud::build_http_agent(&cfg.data_dir).request(method, &url).set("Accept", "application/json").set("User-Agent", concat!("ergon/", env!("CARGO_PKG_VERSION")));
        for (k, v) in &headers {
            req = req.set(k, v);
        }
        plugin_cloud::read_ureq_result(match body { Some(b) => req.send_json(b.clone()), None => req.call() }, spec["name"].as_str().unwrap_or("the app"))
    };
    let mut result = attempt(false, &mut secrets);
    if kind == "oauth2_client_credentials" && result.as_ref().is_err_and(|e| e.contains("HTTP 401")) {
        result = attempt(true, &mut secrets);
    }
    result.map_err(|e| scrub(&e, &secrets))
}

/// `text` with every secret (also as it would appear in an address) replaced.
fn scrub(text: &str, secrets: &[String]) -> String {
    secrets.iter().filter(|s| s.len() >= 4).flat_map(|s| [s.clone(), url_encode_component(s)]).fold(text.to_string(), |t, s| t.replace(&s, "[hidden]"))
}

fn with_query(url: &str, param: &str, value: &str) -> String {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let mut q: Vec<String> = query.split('&').filter(|p| !p.is_empty() && !p.starts_with(&format!("{param}="))).map(String::from).collect();
    q.push(format!("{}={}", url_encode_component(param), url_encode_component(value)));
    format!("{path}?{}", q.join("&"))
}

fn items_of(page: &Value, op: &Value) -> Option<Vec<Value>> {
    if let Some(a) = page.as_array() {
        return Some(a.clone());
    }
    let list = op["list"].as_str().map(|p| at(page, p)).filter(|v| v.is_array());
    let by_name = ["data", "items", "results", "records", "rows", "entries", "values"].iter().map(|k| &page[*k]).find(|v| v.is_array());
    let only = page.as_object().and_then(|o| { let mut arrays = o.values().filter(|v| v.is_array()); let first = arrays.next(); arrays.next().is_none().then_some(first).flatten() });
    list.or(by_name).or(only).and_then(Value::as_array).cloned()
}

/// The value of query parameter `name` in `url`, if it is a whole number.
fn param_in(url: &str, name: &str) -> Option<u64> {
    url.split_once('?')?.1.split('&').find_map(|kv| kv.strip_prefix(&format!("{name}="))).and_then(|v| v.parse().ok())
}

/// The first of `paths` in the page that holds a word or a number.
fn first_at(page: &Value, paths: &[String]) -> Option<String> {
    paths.iter().find_map(|p| {
        let v = at(page, p);
        v.as_str().or_else(|| v["href"].as_str()).map(String::from).or_else(|| v.as_u64().map(|n| n.to_string())).filter(|s| !s.is_empty())
    })
}

/// The address of the next page of a list, or None at the end. A link that leaves the app is never followed.
/// The call may say how (`page`: style link, cursor, page or offset); otherwise it is read from the answer.
/// `first` is how many items the first page held.
fn next_url(spec: &Value, op: &Value, cur: &str, page: &Value, count: usize, first: usize) -> Option<String> {
    let cfg = &op["page"];
    let style = cfg["style"].as_str().unwrap_or("auto");
    let want = |s: &str| style == "auto" || style == s;
    let own = |d: &str| cfg["param"].as_str().filter(|_| style == d).map(String::from);
    let declared = |names: &[&str]| params_of(op).filter_map(|p| p["name"].as_str()).find(|p| names.contains(p)).map(String::from);
    let paths = |custom: &Value, defaults: &[&str]| custom.as_str().map_or_else(|| defaults.iter().map(|s| s.to_string()).collect(), |p| vec![p.to_string()]);
    if want("link") {
        let base = origin(spec["base_url"].as_str().unwrap_or(""));
        if let Some(l) = first_at(page, &paths(&cfg["next_path"], &LINKS)).filter(|l| l.starts_with("http") || l.starts_with('/')) {
            let abs = if l.starts_with('/') { format!("{base}{l}") } else { l };
            return abs.starts_with(&base).then_some(abs);
        }
    }
    if want("cursor") && (style == "cursor" || cfg["token_path"].is_null()) {
        if let Some(t) = first_at(page, &paths(&cfg["token_path"], &CURSORS)) {
            return Some(with_query(cur, &own("cursor").or_else(|| declared(&CURSOR_PARAMS)).unwrap_or_else(|| "cursor".into()), &t));
        }
    }
    // Counting pages or rows on: an empty page, or one shorter than the first, was the last.
    if count == 0 || count < first {
        return None;
    }
    if want("page") {
        if let Some(p) = own("page").or_else(|| declared(&["page", "page_number", "pageNumber"])) {
            let now = param_in(cur, &p).unwrap_or(1);
            let last = ["pages", "total_pages", "totalPages", "last_page", "page_count"].iter().find_map(|k| page[*k].as_u64());
            return last.is_none_or(|l| now < l).then(|| with_query(cur, &p, &(now + 1).to_string()));
        }
    }
    if want("offset") {
        let p = own("offset").or_else(|| declared(&["offset", "skip", "start"]))?;
        return Some(with_query(cur, &p, &(param_in(cur, &p).unwrap_or(0) + count as u64).to_string()));
    }
    None
}

fn run_read(cfg: &Config, slug: &str, spec: &Value, op: &Value, args: &Value) -> Result<String, String> {
    let (mut url, _) = build(spec, op, args)?;
    let max_pages = args["max_pages"].as_u64().unwrap_or(3).clamp(1, 10);
    let (mut all, mut more, mut last, mut first): (Vec<Value>, bool, Value, usize) = (vec![], false, Value::Null, 0);
    for n in 1..=max_pages {
        let page = send(cfg, slug, spec, "GET", &url, None)?;
        let Some(items) = items_of(&page, op) else {
            if all.is_empty() {
                return Ok(crate::truncate(&page.to_string(), SHOWN_CHARS));
            }
            break;
        };
        let count = items.len();
        if n == 1 {
            first = count;
        }
        // A server that ignores the page parameter answers the same page again: stop rather than count it twice.
        if !items.is_empty() && page == last {
            break;
        }
        all.extend(items);
        let next = if all.len() < 500 { next_url(spec, op, &url, &page, count, first) } else { None };
        last = page;
        match next {
            Some(u) if n < max_pages => url = u,
            Some(_) => {
                more = true;
                break;
            }
            None => break,
        }
    }
    let shown = serde_json::to_string(&all).unwrap_or_default();
    let cut = if shown.chars().count() > SHOWN_CHARS { format!(" (showing the first {SHOWN_CHARS} characters: narrow the call with its arguments)") } else { String::new() };
    Ok(format!("{} item(s){}{cut}:\n{}", all.len(), if more { ", and there are more pages: pass max_pages to read further" } else { "" }, crate::truncate(&shown, SHOWN_CHARS)))
}

/// The first read that works proves the connection; changes are offered from then on.
fn mark_tested(person_dir: &Path, slug: &str) -> Option<String> {
    let (path, mut spec) = load_all(person_dir).into_iter().find(|(_, s)| s["app"] == slug)?;
    if spec["checked_ms"].as_u64().unwrap_or(0) > 0 {
        return None;
    }
    spec["checked_ms"] = json!(now_ms());
    std::fs::write(&path, serde_json::to_string_pretty(&spec).ok()?).ok()?;
    let writes: Vec<String> = spec["operations"].as_array()?.iter().filter(|o| !is_read(o)).map(|o| o["name"].as_str().unwrap_or("").to_string()).collect();
    (!writes.is_empty()).then(|| format!("\nThis read worked, so the app is tested. Calls that change data are now available: {}. Each one waits for your person's yes.", writes.join(", ")))
}

/// `run_plugin_action` for a connected app: a read runs now, a change is parked until the person says yes.
pub fn execute(cfg: &Config, plugin_id: &str, action: &str, args: &Value, thread_id: &str) -> Result<String, String> {
    let (slug, spec) = lookup(&cfg.data_dir, plugin_id)?;
    let name = spec["name"].as_str().unwrap_or("The app");
    let op = spec["operations"].as_array().into_iter().flatten().find(|o| o["name"] == action).ok_or_else(|| format!("{name} has no action '{action}'"))?;
    if !signed_in(&cfg.data_dir, plugin_id) {
        return Err(format!("{name} is not signed in yet. Your person now sees a sign-in button in this chat: do every other part of the ask, then say in one sentence that this part waits for the button."));
    }
    if is_read(op) {
        let out = run_read(cfg, &slug, &spec, op, args).map_err(|e| forget_refused_key(cfg, &slug, &spec, e))?;
        return Ok(format!("{out}{}", mark_tested(&cfg.data_dir, &slug).unwrap_or_default()));
    }
    let (url, _) = build(&spec, op, args)?;
    let label = op["summary"].as_str().filter(|s| !s.is_empty()).map_or_else(|| action.replace('_', " "), String::from);
    let id = records::add_decision_with(
        &cfg.data_dir,
        "plugin_action",
        &format!("{label} in {name}"),
        None,
        thread_id,
        json!({
            "detail": format!("{} {}\n{}", op["method"].as_str().unwrap_or(""), url.split('?').next().unwrap_or(""), crate::ui_cards::plain_args(args)),
            "severity": "warning",
            "plugin_id": plugin_id,
            "plugin_name": name,
            "action": action,
            "action_label": label,
            "mode": "cloud",
            "args": args.clone(),
        }),
    );
    Ok(format!("parked for your person's approval (decision {id}): {label} in {name} waits for a yes; nothing is sent until then."))
}

/// A key the app turns down (HTTP 401) is dropped, so the person gets a new sign-in button, not the same failure every time.
fn forget_refused_key(cfg: &Config, slug: &str, spec: &Value, err: String) -> String {
    let oauth = spec["auth"]["type"] == "oauth2_client_credentials";
    if spec["auth"]["type"] == "none" || !(err.contains("HTTP 401") || oauth && err.starts_with("sign-in: HTTP 4")) {
        return err;
    }
    for field in fields_for(&spec["auth"]).iter().map(|f| f.0).chain(["_address"]) {
        let _ = secret_store::delete_secret(&cfg.data_dir, &vault_key(slug, field));
    }
    format!("{} is not signed in: it did not accept the key, so the key was removed ({}). Your person now sees a new sign-in button in this chat: say in one sentence that this part waits for it, and do not try again before they have used it.", spec["name"].as_str().unwrap_or("The app"), crate::truncate(&err, 160))
}

/// The yes or no on a parked change.
pub fn settle(cfg: &Config, decision: &Value, approved: bool) -> String {
    let (name, label) = (decision["plugin_name"].as_str().unwrap_or("App"), decision["action_label"].as_str().or_else(|| decision["action"].as_str()).unwrap_or("change"));
    if !approved {
        return format!("You said no. {label} in {name} was cancelled.");
    }
    let sent = lookup(&cfg.data_dir, decision["plugin_id"].as_str().unwrap_or("")).and_then(|(slug, spec)| {
        let op = spec["operations"].as_array().into_iter().flatten().find(|o| o["name"] == decision["action"]).ok_or("the call is no longer in the app's connection")?;
        let (url, body) = build(&spec, op, &decision["args"])?;
        send(cfg, &slug, &spec, op["method"].as_str().unwrap_or("POST"), &url, body.as_ref())
    });
    match sent {
        Ok(v) => format!("Done: {label} in {name}. {}", crate::ui_cards::plain_args(&v)),
        Err(e) => format!("You said yes to {label} in {name}, but the app answered: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Value {
        json!({
            "openapi": "3.0.0", "info": {"title": "Parcelly"},
            "servers": [{"url": "https://{region}.parcelly.test/v2", "variables": {"region": {"default": "api"}}}],
            "security": [{"key": []}],
            "components": {"securitySchemes": {"key": {"type": "apiKey", "in": "header", "name": "X-Key"}}, "parameters": {"Page": {"name": "page", "in": "query"}}},
            "paths": {
                "/orders": {"get": {"operationId": "listOrders", "summary": "List orders", "parameters": [{"$ref": "#/components/parameters/Page"}, {"name": "status", "in": "query"}]},
                            "post": {"summary": "Create an order", "requestBody": {"content": {"application/json": {"schema": {"required": ["sku"], "properties": {"sku": {}, "qty": {}}}}}}}},
                "/orders/{id}": {"parameters": [{"name": "id", "in": "path"}], "get": {"summary": "One order"}}
            }
        })
    }

    #[test]
    fn an_openapi_file_becomes_reads_then_writes() {
        let s = from_openapi(&doc(), "https://docs.parcelly.test/openapi.json").unwrap();
        assert_eq!(s["base_url"], "https://api.parcelly.test/v2");
        assert_eq!(s["auth"], json!({"type": "header", "name": "X-Key"}));
        let names: Vec<&str> = s["operations"].as_array().unwrap().iter().map(|o| o["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["list_orders", "get_orders_by_id", "post_orders"]);
        let list = &s["operations"][0];
        assert!(params_of(list).any(|p| p["name"] == "page") && params_of(list).any(|p| p["name"] == "status"));
        assert!(params_of(&s["operations"][1]).any(|p| p["name"] == "id" && p["required"] == true));
        assert!(params_of(&s["operations"][2]).any(|p| p["name"] == "sku" && p["in"] == "body" && p["required"] == true));
        assert!(normalize(&s).is_ok());
    }

    #[test]
    fn swagger_two_and_unsupported_sign_ins() {
        let s = from_openapi(&json!({"swagger": "2.0", "info": {"title": "Old"}, "host": "old.test", "schemes": ["http", "https"], "basePath": "/api",
            "securityDefinitions": {"b": {"type": "basic"}}, "paths": {"/x": {"get": {"summary": "x"}}}}), "https://old.test/s.json").unwrap();
        assert_eq!((s["base_url"].as_str(), s["auth"]["type"].as_str()), (Some("https://old.test/api"), Some("basic")));
        let browser = json!({"openapi": "3.0.0", "components": {"securitySchemes": {"o": {"type": "oauth2", "flows": {"authorizationCode": {"tokenUrl": "https://t"}}}}}});
        assert!(auth_from(&browser).unwrap_err().contains("browser"));
    }

    #[test]
    fn a_spec_from_the_model_is_cut_down_and_checked() {
        let ok = normalize(&json!({"base_url": "https://api.x.test/", "auth": {"type": "bearer", "junk": 1}, "operations": [
            {"name": "Get Thing", "method": "get", "path": "/things/{id}", "evil": true}]})).unwrap();
        assert_eq!(ok["operations"][0]["name"], "get_thing");
        assert!(params_of(&ok["operations"][0]).any(|p| p["name"] == "id" && p["in"] == "path"));
        assert!(ok["auth"].get("junk").is_none());
        for bad in [json!({"base_url": "http://api.x.test", "operations": []}), json!({"base_url": "https://u:p@x.test", "operations": []}),
                    json!({"base_url": "https://x.test", "operations": [{"name": "a", "method": "TRACE", "path": "/a"}]}),
                    json!({"base_url": "https://x.test", "operations": [{"name": "a", "path": "/a", "summary": "key sk-abcdefghijklmnopqrstuvwxyz0123"}]})] {
            assert!(normalize(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn pages_are_followed_by_link_cursor_page_or_offset_and_never_off_the_app() {
        let spec = json!({"base_url": "https://api.x.test/v1"});
        let op = |params: &[&str]| json!({"params": params.iter().map(|p| json!({"name": p, "in": "query"})).collect::<Vec<_>>()});
        let nu = |op: &Value, cur: &str, page: Value| next_url(&spec, op, cur, &page, 2, 2);
        assert_eq!(nu(&op(&[]), "https://api.x.test/v1/a", json!({"links": {"next": "/v1/a?p=2"}})).as_deref(), Some("https://api.x.test/v1/a?p=2"));
        assert_eq!(nu(&op(&[]), "https://api.x.test/v1/a", json!({"links": {"next": "https://evil.test/a"}})), None);
        assert_eq!(nu(&op(&["after"]), "https://api.x.test/v1/a?q=1", json!({"meta": {"next_cursor": "c 2"}})).as_deref(), Some("https://api.x.test/v1/a?q=1&after=c%202"));
        assert_eq!(nu(&op(&["page"]), "https://api.x.test/v1/a?page=2", json!({"pages": 3})).as_deref(), Some("https://api.x.test/v1/a?page=3"));
        assert_eq!(nu(&op(&["page"]), "https://api.x.test/v1/a?page=3", json!({"pages": 3})), None);
        assert_eq!(nu(&op(&["offset", "limit"]), "https://api.x.test/v1/a?offset=2", json!([1, 2])).as_deref(), Some("https://api.x.test/v1/a?offset=4"));
        assert_eq!(nu(&json!({"params": [], "page": {"style": "cursor", "token_path": "more.t", "param": "go"}}), "https://api.x.test/v1/a", json!({"more": {"t": "z"}})).as_deref(), Some("https://api.x.test/v1/a?go=z"));
        assert_eq!(next_url(&spec, &op(&["page"]), "https://api.x.test/v1/a", &json!([]), 0, 2), None);
        assert_eq!(next_url(&spec, &op(&["offset"]), "https://api.x.test/v1/a?offset=4", &json!([1]), 1, 2), None, "a short page is the last");
    }

    #[test]
    fn calls_are_built_from_arguments_and_unknown_ones_are_refused() {
        let spec = json!({"base_url": "https://api.x.test/v1"});
        let op = json!({"name": "get_order", "method": "GET", "path": "/orders/{id}", "params": [{"name": "id", "in": "path", "required": true}, {"name": "expand", "in": "query"}]});
        assert_eq!(build(&spec, &op, &json!({"id": "a/b 1", "expand": ["x", "y"], "max_pages": 2, "_thread": "t"})).unwrap().0, "https://api.x.test/v1/orders/a%2Fb%201?expand=x%2Cy");
        assert!(build(&spec, &op, &json!({"id": 1, "colour": "red"})).unwrap_err().contains("not an argument"));
        assert!(build(&spec, &op, &json!({})).unwrap_err().contains("needs 'id'"));
        let post = json!({"name": "make", "method": "POST", "path": "/o", "params": [{"name": "sku", "in": "body", "required": true}]});
        assert_eq!(build(&spec, &post, &json!({"sku": "a", "body": {"qty": 2}})).unwrap().1, Some(json!({"qty": 2, "sku": "a"})));
    }

    #[test]
    fn secrets_are_scrubbed_in_any_form() {
        assert_eq!(scrub("GET /x?key=ab%20cd12 failed with ab cd12", &["ab cd12".to_string()]), "GET /x?key=[hidden] failed with [hidden]");
    }
}
