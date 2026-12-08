//! One door for working in an app: `use_app {app, action, args}`.
//!
//! The agent names the app and what to do; Ergon picks the way in, in this order: the app's own connection (a plugin or a
//! connector), its MCP tools, a program on the computer, then the app's window on their computer. The way that worked is
//! remembered for the company, a way that failed goes last for an hour, and a failure hands over to the next way. A way
//! the company has not connected is never picked, so nothing is held for a yes that could not be delivered.
//! The chosen way is carried out by the tool that always did it (`run_plugin_action`, `invoke_connector`, an `mcp.` tool,
//! `run_cli_adapter`, `desktop_action`), so approvals, refusals and every guard are unchanged.

use crate::tools::ToolCtx;
use crate::{cli_anything, connectors, desktop_control, mcp, plugin_cloud, plugins, records, remote_tunnel, Config};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// A way that failed goes last in line for this long.
const BAD_MS: u64 = 3_600_000;
const NOISE: &[&str] = &["app", "apps", "application", "program", "software", "the", "my", "our", "a", "window", "client"];
const WINDOW_ACTIONS: &[&str] = &["open_app", "read_window", "click", "type_text", "press", "screenshot"];
const WINDOW_ARGS: &[&str] = &["element", "text", "key", "x", "y", "append"];

/// One way into an app.
struct Way {
    /// 0 the app's own connection, 1 its MCP tools, 2 a program, 3 its window, 9 a sign-in still to do.
    rank: u8,
    key: String,
    label: String,
    /// What the app can do through this way, as the agent reads it.
    can: String,
    /// The tool call that does the asked action through this way, when this way has one.
    call: Option<(String, Value)>,
}

/// What a picked way remembers, so the loop can note how it went and hand over to the next way.
pub struct Via {
    app: String,
    way: String,
    ask: Value,
}

fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| match w.to_lowercase().as_str() {
            "email" | "emails" | "inbox" | "mails" => "mail".to_string(),
            low => low.to_string(),
        })
        .collect();
    // Gmail and Hotmail are mail too, but "email" must not reach Outlook by the brand, nor "Gmail" by the word.
    if out.iter().any(|w| w.len() > 4 && w.ends_with("mail")) {
        out.push("mail".to_string());
    }
    out
}

fn wanted(app: &str) -> Vec<String> {
    words(app).into_iter().filter(|w| !NOISE.contains(&w.as_str())).collect()
}

fn fits(want: &[String], have: &[String]) -> bool {
    !want.is_empty() && want.iter().all(|w| have.contains(w))
}

fn norm(action: &str) -> String {
    action.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase()
}

/// The item an action names: exactly, or by its first letters when only one item starts that way ("send" for send_mail).
fn named<T>(items: Vec<(String, T)>, act: &str) -> Option<T> {
    let mut starts = Vec::new();
    for (name, t) in items {
        let n = norm(&name);
        if n == act {
            return Some(t);
        }
        if act.len() >= 3 && n.starts_with(act) {
            starts.push(t);
        }
    }
    (starts.len() == 1).then(|| starts.remove(0))
}

fn memory_path(root: &Path) -> PathBuf {
    root.join("app_routes.json")
}

fn load(root: &Path) -> Value {
    std::fs::read_to_string(memory_path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

/// What is remembered for an app: the way that last worked, and the ways that failed lately with when.
fn standing(root: &Path, app: &str) -> (Option<String>, HashMap<String, u64>) {
    let state = load(root);
    let bad = state[app]["bad"].as_object().map(|m| m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_u64()?))).collect()).unwrap_or_default();
    (state[app]["good"].as_str().map(str::to_string), bad)
}

/// Remember how a way went: a way that worked is tried first among its equals, one that failed goes last for an hour.
pub fn note(root: &Path, via: &Via, ok: bool) {
    lock_file!(memory_path(root));
    let mut state = load(root);
    if !state.is_object() {
        state = json!({});
    }
    let entry = &mut state[via.app.as_str()];
    if !entry.is_object() {
        *entry = json!({});
    }
    if ok {
        entry["good"] = json!(via.way);
        if let Some(bad) = entry["bad"].as_object_mut() {
            bad.remove(&via.way);
        }
    } else {
        if entry["good"] == json!(via.way) {
            entry.as_object_mut().map(|o| o.remove("good"));
        }
        entry["bad"][via.way.as_str()] = json!(records::now_millis());
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
        let _ = crate::tools::atomic_write_bytes_with_mode(&memory_path(root), &bytes, Some(0o600));
    }
}

/// The program that goes with an app's name, when the app has a command line of its own.
fn program_for(want: &[String]) -> Option<&str> {
    match want {
        [one] => Some(match one.as_str() {
            "github" => "gh",
            "azure" => "az",
            other => other,
        }),
        _ => None,
    }
}

/// The ways into `app` that this person has now, with the call for `action` where a way has one.
/// `deep` also looks at programs and windows on their computer, which costs a probe each.
fn ways(cfg: &Config, ctx: &ToolCtx, app: &str, action: &str, args: &Value, deep: bool) -> Vec<Way> {
    let want = wanted(app);
    let act = norm(action);
    let root = &ctx.root_data_dir;
    let mut out = Vec::new();

    // 0: the app's own connection. A plugin installed from an MCP server is that server's tools, found below.
    let mut servers: Vec<String> = Vec::new();
    for p in plugins::list_plugins_json(&cfg.data_dir)["plugins"].as_array().into_iter().flatten() {
        let (id, name) = (p["id"].as_str().unwrap_or(""), p["name"].as_str().unwrap_or(""));
        if !fits(&want, &words(&format!("{id} {name} {}", p["suite_label"].as_str().unwrap_or("")))) {
            continue;
        }
        if let Some(server) = p["linked_mcp_server_id"].as_str() {
            servers.push(server.to_string());
            continue;
        }
        let ready = p["enabled"] == true && (p["oauth_connected"] == true || p["cloud_connected"] == true || p["local_ready"] == true);
        let signin = !ready && plugin_cloud::provider_for_plugin(id).is_some_and(|prov| plugin_cloud::is_provider_configured(root, prov));
        if !ready && !signin {
            continue;
        }
        let actions = p["actions"].as_array().into_iter().flatten().map(|a| (a["name"].as_str().unwrap_or("").to_string(), a["name"].clone())).collect();
        let call = named(actions, &act).map(|name| ("run_plugin_action".to_string(), json!({"plugin_id": id, "action": name, "args": args})));
        let (rank, state) = if ready { (0, "connected") } else { (9, "needs your person to sign in first") };
        out.push(Way { rank, key: format!("plugin:{id}"), label: name.to_string(), can: format!("{state}; {}", plugins::action_list(p)), call });
    }
    let sends = ["send", "post", "notify", "trigger", "call"].iter().any(|s| act.starts_with(s));
    let policy = crate::load_workspace_policy(&cfg.data_dir);
    for c in connectors::list_connectors_json(&cfg.data_dir, &policy)["outbound"].as_array().into_iter().flatten() {
        let (id, name) = (c["id"].as_str().unwrap_or(""), c["name"].as_str().unwrap_or(""));
        if c["enabled"] != true || !fits(&want, &words(&format!("{id} {name}"))) {
            continue;
        }
        let call = sends.then(|| ("invoke_connector".to_string(), json!({"connector_id": id, "payload": args})));
        out.push(Way { rank: 0, key: format!("connector:{id}"), label: name.to_string(), can: "connected; send (the payload is the args)".to_string(), call });
    }

    // 1: its MCP tools.
    let listed = mcp::list_mcp_servers_json(&cfg.data_dir, &policy);
    let tools = mcp::load_enabled_mcp_tools(&cfg.data_dir);
    for s in listed["servers"].as_array().into_iter().flatten() {
        let id = s["id"].as_str().unwrap_or("");
        if s["enabled"] != true || !(servers.iter().any(|x| x == id) || fits(&want, &words(&format!("{id} {}", s["name"].as_str().unwrap_or(""))))) {
            continue;
        }
        let prefix = format!("mcp.{id}.");
        let own: Vec<_> = tools.iter().filter(|(full, _, _)| full.starts_with(&prefix)).collect();
        let can = own.iter().map(|(full, _, params)| format!("{} {{{}}}", &full[prefix.len()..], params.join(", "))).collect::<Vec<_>>().join(", ");
        let call = named(own.iter().map(|(full, _, _)| (full[prefix.len()..].to_string(), full.clone())).collect(), &act).map(|full| (full, args.clone()));
        out.push(Way { rank: 1, key: format!("mcp:{id}"), label: s["name"].as_str().unwrap_or(id).to_string(), can: format!("its tools: {can}"), call });
    }
    if !deep {
        return out;
    }

    // 2: a program on this computer (never on a company server, which has no one's computer to run it on).
    if !crate::auth::is_shared_server(root) {
        if let Some(bin) = program_for(&want).filter(|b| cli_anything::is_safe_binary_name(b) && cli_anything::installed(b)) {
            let given: Vec<String> = match &args["args"] {
                Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
                _ => action.split_whitespace().skip_while(|w| w.eq_ignore_ascii_case("run")).map(str::to_string).collect(),
            };
            let call = (!given.is_empty()).then(|| ("run_cli_adapter".to_string(), json!({"program": bin, "args": given})));
            out.push(Way { rank: 2, key: format!("cli:{bin}"), label: bin.to_string(), can: "the program on this computer; action is its command words, like \"status\"".to_string(), call });
        }
    }

    // 3: the app's window on their computer, found by its title.
    let own_pc = desktop_control::list_nodes_for(root, &ctx.person_id, false).iter().any(|n| n.driver == "sim" || remote_tunnel::is_node_connected(&n.id));
    if own_pc {
        let admin = desktop_control::is_caller_admin(root, &ctx.person_id);
        let screen = desktop_control::execute_desktop_action(root, &ctx.person_id, admin, None, "ui.windows", &json!({})).ok().map(|o| o.result["screen"].as_str().unwrap_or("").to_string()).unwrap_or_default();
        let window = screen.lines().find(|l| fits(&want, &words(l))).and_then(|l| l.split(" | ").next()).map(str::to_string);
        if window.is_some() || act == "openapp" {
            let call = WINDOW_ACTIONS.iter().find(|w| norm(w) == act).and_then(|w| {
                let mut c = Map::new();
                c.insert("action".into(), json!(w));
                match (&window, *w) {
                    (_, "open_app") => c.insert("program".into(), json!(app)),
                    (Some(id), _) => c.insert("window".into(), json!(id)),
                    (None, _) => return None,
                };
                for k in WINDOW_ARGS.iter().filter(|k| !args[**k].is_null()) {
                    c.insert((*k).into(), args[*k].clone());
                }
                Some(("desktop_action".to_string(), Value::Object(c)))
            });
            out.push(Way { rank: 3, key: "desktop".to_string(), label: app.to_string(), can: "its window on their computer; action read_window, click {element}, type_text {element, text}, press {key}, screenshot, or open_app".to_string(), call });
        }
    }
    out
}

fn connected_now(cfg: &Config) -> String {
    let mut names: Vec<String> = plugins::list_plugins_json(&cfg.data_dir)["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["cloud_connected"] == true && p["linked_mcp_server_id"].is_null())
        .filter_map(|p| p["name"].as_str().map(str::to_string))
        .collect();
    let policy = crate::load_workspace_policy(&cfg.data_dir);
    names.extend(mcp::list_mcp_servers_json(&cfg.data_dir, &policy)["servers"].as_array().into_iter().flatten().filter(|s| s["enabled"] == true).filter_map(|s| s["name"].as_str().map(str::to_string)));
    if names.is_empty() { "nothing yet".to_string() } else { names.join(", ") }
}

/// Picks the way for one ask, or says why not. `Err((true, text))` is a failure, `Err((false, text))` an answer to read.
fn pick(cfg: &Config, ctx: &ToolCtx, ask: &Value) -> Result<(Way, Value), (bool, String)> {
    let app = ask["app"].as_str().map(str::trim).filter(|s| !s.is_empty()).ok_or((true, "use_app needs args.app: the app's name, like \"Outlook\", \"email\", \"Linear\" or \"git\"".to_string()))?;
    let action = ask["action"].as_str().map(str::trim).unwrap_or("");
    // A model that puts the arguments beside "app" and "action" instead of inside "args" still gets heard.
    let args = if ask["args"].is_null() {
        Value::Object(ask.as_object().into_iter().flatten().filter(|(k, _)| !["app", "action", "tried"].contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
    } else {
        ask["args"].clone()
    };
    let key = wanted(app).join(" ");
    let tried: Vec<&str> = ask["tried"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let (good, bad) = standing(&ctx.root_data_dir, &key);
    let now = records::now_millis();
    let order = |w: &Way| (bad.get(&w.key).is_some_and(|t| now.saturating_sub(*t) < BAD_MS), w.rank, good.as_deref() != Some(w.key.as_str()));
    let callable = |all: Vec<Way>| {
        let mut ready: Vec<Way> = all.into_iter().filter(|w| w.call.is_some() && !tried.contains(&w.key.as_str())).collect();
        ready.sort_by_key(order);
        ready.into_iter().next()
    };
    if action.is_empty() {
        let mut all = ways(cfg, ctx, app, action, &args, true);
        all.sort_by_key(order);
        let lines: Vec<String> = all.iter().map(|w| format!("- {} ({}): {}", w.label, w.key.split(':').next().unwrap_or(""), w.can)).collect();
        return Err((false, if lines.is_empty() { none(cfg, app) } else { format!("Ways into {app}, in the order Ergon uses them:\n{}\nCall use_app again with app, action and args to do one.", lines.join("\n")) }));
    }
    // The cheap ways first; the program and window probes only when they gave nothing, or only a way that failed lately.
    let way = match callable(ways(cfg, ctx, app, action, &args, false)).filter(|w| !order(w).0) {
        Some(w) => w,
        None => {
            let all = ways(cfg, ctx, app, action, &args, true);
            let seen: Vec<String> = all.iter().filter(|w| !tried.contains(&w.key.as_str())).map(|w| format!("{}: {}", w.label, w.can)).collect();
            match callable(all) {
                Some(w) => w,
                None if seen.is_empty() => return Err((true, if tried.is_empty() { none(cfg, app) } else { "Every way into this app failed. Tell your person what failed and do the rest from their files.".to_string() })),
                None => return Err((true, format!("None of the ways into {app} does \"{action}\". {} Pick one of those actions, or call use_app with just the app to see them.", seen.join("; ")))),
            }
        }
    };
    Ok((way, ask.clone()))
}

fn none(cfg: &Config, app: &str) -> String {
    format!("Ergon has no way into {app} for this company. It is connected to: {}. Do not try other tools for {app}: tell your person, and work from files they export from it (CSV or Excel), or call learn_task to build a way to do this.", connected_now(cfg))
}

/// Turns a `use_app` call into the call that does it, before any rule is checked. A call that cannot be done becomes
/// `use_app` again with `say` set: `execute` answers with it.
pub fn route(cfg: &Config, ctx: &ToolCtx, tool: String, args: &mut Value) -> (String, Option<Via>) {
    if tool != "use_app" {
        return (tool, None);
    }
    match pick(cfg, ctx, args) {
        Ok((way, ask)) => {
            let (name, call) = way.call.expect("only callable ways are picked");
            *args = call;
            let app = wanted(ask["app"].as_str().unwrap_or("")).join(" ");
            (name, Some(Via { app, way: way.key, ask }))
        }
        Err((failed, say)) => {
            *args = json!({"say": say, "failed": failed});
            (tool, None)
        }
    }
}

/// The answer to a `use_app` call that did not become another call.
pub fn execute(args: &Value) -> Result<String, String> {
    let say = args["say"].as_str().unwrap_or("use_app needs args.app").to_string();
    if args["failed"].as_bool().unwrap_or(true) { Err(say) } else { Ok(say) }
}

/// Whether a failed step says the way is broken. A no from the person or a refused step is an answer instead.
pub fn broke(failure: &str) -> bool {
    !(failure.contains("blocked:") || failure.contains("said NO"))
}

/// After a way failed: the same ask, to be run next without asking the model again, if another way is left.
pub fn next_call(cfg: &Config, ctx: &ToolCtx, via: &Via) -> Option<Value> {
    let mut ask = via.ask.clone();
    let mut tried = ask["tried"].as_array().cloned().unwrap_or_default();
    tried.push(json!(via.way));
    ask["tried"] = Value::Array(tried);
    pick(cfg, ctx, &ask).ok().map(|(_, ask)| json!({"tool": "use_app", "args": ask}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_by_whole_words_and_email_is_any_mail_but_gmail_is_only_gmail() {
        let outlook = words("outlook-mail Outlook Mail");
        let gmail = words("google-gmail Gmail");
        assert!(fits(&wanted("email"), &outlook) && fits(&wanted("email"), &gmail));
        assert!(fits(&wanted("Outlook"), &outlook) && !fits(&wanted("Outlook"), &gmail));
        assert!(fits(&wanted("Gmail"), &gmail) && !fits(&wanted("Gmail"), &outlook));
        assert!(fits(&wanted("the Outlook app"), &outlook) && !fits(&wanted("Linear"), &outlook));
        assert!(!fits(&wanted(""), &outlook) && !fits(&wanted("program"), &outlook));
        assert_eq!(norm("send-mail"), norm("Send Mail"));
        assert_eq!(program_for(&wanted("GitHub")), Some("gh"));
        assert_eq!(program_for(&wanted("Acme Billing")), None);
    }

    #[test]
    fn an_action_is_found_by_name_or_by_its_first_letters_when_only_one_fits() {
        let items = || vec![("send_mail".to_string(), 1), ("search_mail".to_string(), 2), ("read_inbox".to_string(), 3)];
        assert_eq!(named(items(), &norm("send-mail")), Some(1));
        assert_eq!(named(items(), "send"), Some(1));
        assert_eq!(named(items(), "read"), Some(3));
        assert_eq!(named(items(), "se"), None, "too short to mean one");
        assert_eq!(named(items(), "sea"), Some(2));
        assert_eq!(named(vec![("send_mail".to_string(), 1), ("send_sms".to_string(), 2)], "send"), None, "two fit: the agent is asked which");
        assert!(broke("service unavailable") && !broke("blocked: air-gapped") && !broke("your person said NO"));
    }

    #[test]
    fn what_worked_is_remembered_and_what_failed_is_demoted() {
        let root = std::env::temp_dir().join(format!("ergon-app-route-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let via = |way: &str| Via { app: "email".into(), way: way.into(), ask: json!({}) };
        assert_eq!(standing(&root, "email"), (None, HashMap::new()));
        note(&root, &via("plugin:outlook-mail"), true);
        assert_eq!(standing(&root, "email").0.as_deref(), Some("plugin:outlook-mail"));
        note(&root, &via("plugin:outlook-mail"), false);
        let (good, bad) = standing(&root, "email");
        assert_eq!(good, None, "a way that failed is not the remembered one");
        assert!(bad.contains_key("plugin:outlook-mail"));
        note(&root, &via("plugin:outlook-mail"), true);
        assert!(standing(&root, "email").1.is_empty(), "working again clears the failure");
        let _ = std::fs::remove_dir_all(&root);
    }
}
