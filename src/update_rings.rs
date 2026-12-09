//! Every company PC keeps Ergon up to date, in safe rings.
//!
//! **The rule.** The first ring is the administrators' PCs and any PCs an administrator names as pilots.
//! It takes a new version first. Everyone else is told to take it only after the first ring has run it
//! cleanly for a few hours, and then a few PCs at a time. A PC that has to put the old version back, or a
//! version the box itself held back, stops the rest at once, and the administrator gets one card.
//!
//! **Who does what.** The box decides and tells; each PC updates itself the way it always has. Its node agent
//! (the part of Ergon on the PC that talks to the box) asks the PC's own Ergon, over the PC's loopback
//! address, to install and restart, so the signature check, the kept copy of the old version and the
//! automatic swap-back are the ones already proven. The box never sends a program: it names a version and the
//! PC fetches and checks that version from its own release channel.
//!
//! **What the box learns.** Each node agent reports what its PC's Ergon says (version, a newer one, on trial,
//! put back) on connect, every ten minutes and whenever it changes. The box keeps the latest report per PC in
//! `company/update_rings.json`; the IT desk's watch tick reads it and dispatches (`duty`).

use crate::company_sign_in::Line;
use crate::desktop_control::{self, DesktopNode};
use crate::it_duties::Ctx;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::update::{is_newer, parse_version};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HOUR: u64 = 3_600_000;
/// How long the first ring runs a version cleanly before everyone else is told to take it.
const SOAK: u64 = 6 * HOUR;
/// PCs of the last ring told at once; the next ones wait until these have come back on the new version.
const BATCH: usize = 10;
/// A PC that was told is given this long before it is told again.
const RETELL: u64 = 3 * HOUR;
/// A PC told this recently that has not yet shown the new version is still working on it.
const BUSY: u64 = HOUR / 2;

/// A setting an operator or a test may change by environment variable.
fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

fn soak() -> u64 {
    setting("ERGON_RING_SOAK_SECS", SOAK / 1000) * 1000
}

fn path(root: &Path) -> PathBuf {
    crate::company_db::company_dir(root).join("update_rings.json")
}

fn load(root: &Path) -> Value {
    std::fs::read_to_string(path(root)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn edit<T>(root: &Path, f: impl FnOnce(&mut Value) -> T) -> T {
    let p = path(root);
    lock_file!(p);
    let mut st = load(root);
    let r = f(&mut st);
    if let Ok(bytes) = serde_json::to_vec(&st) {
        let _ = atomic_write_bytes_with_mode(&p, &bytes, Some(0o600));
    }
    r
}

fn word(v: &Value, cap: usize) -> String {
    v.as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(cap).collect()
}

/// A plain version number, or nothing.
fn version(v: &Value) -> Option<String> {
    let s = word(v, 20);
    parse_version(&s).map(|_| s)
}

// ---------------------------------------------------------------------------------------------------------------------
// On each PC
// ---------------------------------------------------------------------------------------------------------------------

/// What the PC's own installing is doing, told to the box in the next report.
static INSTALL: Mutex<Option<Value>> = Mutex::new(None);
static INSTALLING: AtomicBool = AtomicBool::new(false);
/// Set when the node agent is older than the Ergon beside it: the command line then starts it afresh.
static RESTART_WANTED: AtomicBool = AtomicBool::new(false);

pub fn restart_wanted() -> bool {
    RESTART_WANTED.load(Ordering::Acquire)
}

/// The address of this PC's own Ergon: the port its installer wrote down, else the usual one.
fn local_base(data_dir: &Path) -> String {
    let port = std::env::var("ERGON_LOCAL_PORT").ok().or_else(|| {
        let env = std::fs::read_to_string(data_dir.join("ergon.env")).ok()?;
        env.lines().find_map(|l| l.trim().strip_prefix("ERGON_PORT=").map(|p| p.trim().to_string()))
    });
    format!("http://127.0.0.1:{}", port.and_then(|p| p.parse::<u16>().ok()).unwrap_or(8787))
}

/// One call to this PC's own Ergon. The answer's text is kept for a refusal, so the reason reaches the box.
fn local(base: &str, method: &str, path: &str, secs: u64) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(secs)).build();
    let req = agent.request(method, &format!("{base}{path}")).set("Origin", base);
    let res = if method == "POST" { req.send_json(json!({})) } else { req.call() };
    match res {
        Ok(r) => r.into_json::<Value>().map_err(|e| format!("the answer was not readable: {e}")),
        Err(ureq::Error::Status(code, r)) => {
            let said = r.into_json::<Value>().ok().and_then(|v| v["error"].as_str().map(str::to_string));
            Err(said.unwrap_or_else(|| format!("this PC's Ergon answered {code}")))
        }
        Err(e) => Err(format!("this PC's Ergon did not answer: {e}")),
    }
}

fn note_install(state: &str, version: &str, error: Option<&str>) {
    *INSTALL.lock().unwrap_or_else(|p| p.into_inner()) = Some(json!({"version": version, "state": state, "error": error, "ms": now_millis()}));
}

/// The box asked this PC to take a version. It is done in the background (it can take minutes and wait for a
/// task to finish); the box learns the outcome from the next reports.
pub fn node_install(data_dir: &Path, params: &Value) -> Result<Value, String> {
    let want = version(&params["version"]).ok_or("no version was named")?;
    if INSTALLING.swap(true, Ordering::AcqRel) {
        return Ok(json!({"ok": true, "started": false}));
    }
    let base = local_base(data_dir);
    note_install("working", &want, None);
    std::thread::spawn(move || {
        match install_through_local(&base, &want) {
            Ok(()) => note_install("restarting", &want, None),
            Err(e) => note_install("failed", &want, Some(&e)),
        }
        INSTALLING.store(false, Ordering::Release);
    });
    Ok(json!({"ok": true, "started": true}))
}

fn install_through_local(base: &str, want: &str) -> Result<(), String> {
    let seen = local(base, "POST", "/api/update/check", 60)?;
    if seen["latest"].as_str() != Some(want) || seen["available"] != json!(true) {
        return Err(format!("this PC sees {} as the newest version, not {want}", seen["latest"].as_str().unwrap_or("nothing")));
    }
    local(base, "POST", "/api/update/install", 300)?;
    // A running task is never cut off: wait for a quiet moment. Three hours at most; the new version
    // also starts by itself at the next restart.
    for _ in 0..360 {
        match local(base, "POST", "/api/update/restart", 30) {
            Ok(_) => return Ok(()),
            Err(e) if e.contains("still running") => std::thread::sleep(Duration::from_secs(30)),
            Err(e) => return Err(e),
        }
    }
    Err("a task kept running for three hours, so the new version starts at the next restart".to_string())
}

/// The build this node agent runs.
fn node_version() -> String {
    std::env::var("ERGON_NODE_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").to_string())
}

/// What the PC's own Ergon says about itself, for the box. `service` is "up" or "down".
fn read_local(data_dir: &Path) -> Value {
    let install = INSTALL.lock().unwrap_or_else(|p| p.into_inner()).clone().unwrap_or(Value::Null);
    match local(&local_base(data_dir), "GET", "/api/update", 5) {
        Ok(s) => json!({
            "service": "up", "node": node_version(), "current": s["current"], "latest": s["latest"], "available": s["available"],
            "staged": s["staged"], "undone": s["undone"], "on_trial": s["on_trial"], "install": install,
        }),
        Err(_) => json!({"service": "down", "node": node_version(), "install": install}),
    }
}

/// The node agent runs the build it was started with; after its PC's Ergon has moved on it starts over.
fn stale(node: &str, service: &Value) -> bool {
    service["service"] == "up" && service["on_trial"] == json!(false) && service["staged"].is_null()
        && matches!((parse_version(node), parse_version(service["current"].as_str().unwrap_or(""))), (Some(n), Some(s)) if s > n)
}

/// Dropping it ends the reporting thread.
pub struct Reporter(Arc<AtomicBool>);

impl Drop for Reporter {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Tells the box how this PC's Ergon is doing, at once and then whenever it changes (and every ten minutes).
pub fn spawn_reporter(data_dir: PathBuf, stop: Arc<AtomicBool>, tx: Sender<Value>) -> Reporter {
    let done = Arc::new(AtomicBool::new(false));
    let ended = done.clone();
    std::thread::spawn(move || {
        let node = node_version();
        let (mut last, mut sent, mut behind) = (Value::Null, Instant::now(), 0);
        let mut first = true;
        while !stop.load(Ordering::Acquire) && !ended.load(Ordering::Acquire) {
            let now = read_local(&data_dir);
            if first || now != last || sent.elapsed() > Duration::from_secs(600) {
                let msg = json!({"jsonrpc": "2.0", "id": format!("ur-{}", now_millis()), "method": "update.report", "params": now});
                if tx.send(msg).is_err() {
                    return;
                }
                (last, sent, first) = (now.clone(), Instant::now(), false);
            }
            // Two quiet looks in a row, so one moment of restarting never counts.
            behind = if stale(&node, &now) { behind + 1 } else { 0 };
            if behind >= 2 {
                RESTART_WANTED.store(true, Ordering::Release);
                stop.store(true, Ordering::Release);
                return;
            }
            for _ in 0..setting("ERGON_RING_POLL_SECS", 30) {
                if stop.load(Ordering::Acquire) || ended.load(Ordering::Acquire) {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        }
    });
    Reporter(done)
}

// ---------------------------------------------------------------------------------------------------------------------
// On the box
// ---------------------------------------------------------------------------------------------------------------------

/// A node agent's report arrived. Kept as it is told, and two facts are noted at once: this PC runs the
/// version without trouble, or it put a version back.
pub fn on_report(root: &Path, node: &DesktopNode, p: &Value) {
    let now = now_millis();
    let (current, undone) = (version(&p["current"]), version(&p["undone"]));
    let up = p["service"] == "up";
    let settled = up && p["on_trial"] == json!(false) && p["staged"].is_null();
    edit(root, |st| {
        st["pcs"][&node.id] = json!({
            "name": node.name, "owner": node.owner_person_id, "at": now, "service": if up { "up" } else { "down" }, "node": version(&p["node"]),
            "current": current, "latest": version(&p["latest"]).filter(|_| p["available"] == json!(true)),
            "staged": version(&p["staged"]), "on_trial": p["on_trial"] == json!(true),
            "install": {"version": version(&p["install"]["version"]), "state": word(&p["install"]["state"], 20), "error": word(&p["install"]["error"], 300)},
            "sent": st["pcs"][&node.id]["sent"],
        });
        if let (true, Some(v)) = (settled, &current) {
            if st["versions"][v]["kept"][&node.id].is_null() {
                st["versions"][v]["kept"][&node.id] = json!(now);
            }
        }
        if let Some(v) = undone {
            if st["versions"][&v]["red"].is_null() {
                let line = format!("{} went back to {} because {v} did not work there", node.name, current.as_deref().unwrap_or("the old version"));
                st["versions"][&v]["red"] = json!({"pc": node.name, "line": line, "ms": now});
            }
        }
    });
}

/// The newest version any PC has said exists or runs.
fn newest(st: &Value) -> Option<String> {
    let mut all: Vec<String> = st["pcs"].as_object()?.values().flat_map(|p| [version(&p["latest"]), version(&p["current"])]).flatten().collect();
    all.sort_by_key(|v| parse_version(v));
    all.pop()
}

/// The PCs of the first ring: administrators' own and the pilots an administrator named.
fn first_ring(st: &Value, nodes: &[DesktopNode], is_admin: &dyn Fn(&str) -> bool) -> HashSet<String> {
    let named: HashSet<&str> = st["first"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    nodes.iter().filter(|n| named.contains(n.id.as_str()) || is_admin(&n.owner_person_id)).map(|n| n.id.clone()).collect()
}

fn all_nodes(root: &Path) -> Vec<DesktopNode> {
    desktop_control::list_nodes_for(root, "", true)
}

/// Whether the last ring may be told about `v`: the first ring has run it cleanly long enough (or there is no
/// first ring to wait for, or an administrator said to go).
fn last_ring_open(st: &Value, v: &str, first: &HashSet<String>, now: u64, soak: u64) -> bool {
    let first_kept = st["versions"][v]["kept"].as_object().into_iter().flatten().filter(|(id, _)| first.contains(*id)).filter_map(|(_, ms)| ms.as_u64()).min();
    st["versions"][v]["go"] == json!(true) || first.is_empty() || first_kept.is_some_and(|ms| now.saturating_sub(ms) >= soak)
}

/// The version the box itself was told not to install (a try on the company's work made it worse).
fn held_here(root: &Path) -> Option<String> {
    crate::update::held_on_disk(root).map(|(v, _)| v)
}

/// Tells the PCs that are due to take the newest version. Returns (PC, version) for each one told.
pub fn tick(root: &Path, first: &HashSet<String>, now: u64) -> Vec<(String, String)> {
    let st = load(root);
    let Some(v) = newest(&st) else { return vec![] };
    let stopped = st["versions"][&v]["red"].is_object() && st["versions"][&v]["go"] != json!(true);
    if st["paused"] == json!(true) || stopped || held_here(root).as_deref() == Some(v.as_str()) {
        return vec![];
    }
    let open = last_ring_open(&st, &v, first, now, soak());
    // Told lately and not yet through its trial: the next PCs wait for these, so a bad version shows in a few PCs, not all.
    let busy = |id: &String, p: &Value| p["sent"]["version"] == json!(v) && now.saturating_sub(p["sent"]["ms"].as_u64().unwrap_or(0)) < BUSY && st["versions"][&v]["kept"][id].is_null();
    let mut working = st["pcs"].as_object().into_iter().flatten().filter(|(id, p)| !first.contains(*id) && busy(id, p)).count();
    let batch = setting("ERGON_RING_BATCH", BATCH as u64) as usize;
    let mut told = Vec::new();
    for n in all_nodes(root) {
        let p = &st["pcs"][&n.id];
        let behind = p["service"] == "up" && version(&p["current"]).is_some_and(|c| is_newer(&v, &c)) && p["staged"] != json!(v);
        let again = p["sent"]["version"] != json!(v) || now.saturating_sub(p["sent"]["ms"].as_u64().unwrap_or(0)) >= RETELL;
        let in_first = first.contains(&n.id);
        if !behind || !again || !(in_first || open && working < batch) || !crate::remote_tunnel::is_node_connected(&n.id) {
            continue;
        }
        let said = crate::remote_tunnel::rpc_call(root, &n.id, "update.install", json!({"version": v}), "update-rings", "admin", None, 20_000, None, None);
        if said.is_ok() {
            edit(root, |st| st["pcs"][&n.id]["sent"] = json!({"version": v, "ms": now}));
            working += usize::from(!in_first);
            told.push((n.name.clone(), v.clone()));
        }
    }
    told
}

/// The IT desk's standing duty: tell the PCs that are due, and speak up once when a version is stopped.
pub fn duty(ctx: &Ctx, now: u64, notify: &mut impl FnMut(&str, &str, &str)) {
    let root = &ctx.root.data_dir;
    let st = load(root);
    let first = first_ring(&st, &all_nodes(root), &|id| ctx.auth.role_for_person(id).is_admin());
    tick(root, &first, now);
    let Some(v) = newest(&load(root)) else { return };
    let st = load(root);
    let red = &st["versions"][&v]["red"];
    if !red.is_object() || st["versions"][&v]["told"] == json!(true) || st["versions"][&v]["go"] == json!(true) {
        return;
    }
    let (on, total) = counts(&st, &v);
    let line = word(&red["line"], 300);
    let summary = format!("Version {v} stopped at the first ring: {}", word(&red["pc"], 60));
    let lines = [
        format!("{line}. The rest of the PCs have not been told to take {v} and stay as they are."),
        format!("{on} of {total} PCs run {v} now. Nothing more goes out until a newer version comes, or until you say \"update everyone to {v} anyway\"."),
    ];
    for (pid, dir) in crate::it_duties::admin_dirs(ctx) {
        crate::it_duties::post_finding(&dir, &format!("Update {v} stopped"), &summary, &lines, &format!("rings:{v}"));
        notify(&pid, &summary, &lines[0]);
    }
    edit(root, |st| st["versions"][&v]["told"] = json!(true));
}

fn counts(st: &Value, v: &str) -> (usize, usize) {
    let pcs: Vec<&Value> = st["pcs"].as_object().into_iter().flatten().map(|(_, p)| p).collect();
    (pcs.iter().filter(|p| p["current"] == json!(v)).count(), pcs.len())
}

/// One line per PC for an administrator's question ("which PCs are on the new version, and why not the others?").
pub fn rows(root: &Path, now: u64, is_admin: &dyn Fn(&str) -> bool) -> Vec<Value> {
    let st = load(root);
    let nodes = all_nodes(root);
    let first = first_ring(&st, &nodes, is_admin);
    let newest = newest(&st);
    let soak_over = newest.as_deref().is_some_and(|v| last_ring_open(&st, v, &first, now, soak()));
    nodes
        .iter()
        .map(|n| {
            let p = &st["pcs"][&n.id];
            let (cur, ring) = (word(&p["current"], 20), if first.contains(&n.id) { "first" } else { "everyone" });
            let state = match (p["current"].as_str(), newest.as_deref()) {
                _ if p.is_null() => "has not reported yet".to_string(),
                _ if p["service"] == "down" => "Ergon is not running on this PC".to_string(),
                (Some(c), Some(v)) if c == v => format!("up to date on {v}"),
                (_, Some(v)) if st["versions"][v]["red"].is_object() && st["versions"][v]["go"] != json!(true) => format!("{v} is stopped: {}", word(&st["versions"][v]["red"]["line"], 200)),
                (_, Some(v)) if st["paused"] == json!(true) => format!("updates are paused; {v} is waiting"),
                (_, Some(v)) if p["install"]["state"] == "failed" && p["install"]["version"] == json!(v) => format!("could not take {v}: {}", word(&p["install"]["error"], 200)),
                (_, Some(v)) if p["staged"] == json!(v) || p["install"]["state"] == "restarting" => format!("{v} is in; starts at the next restart"),
                (_, Some(v)) if ring == "everyone" && !soak_over => format!("waiting for the first ring to run {v} cleanly for {} hours", soak() / HOUR),
                (_, Some(v)) => format!("{v} is on its way to this PC"),
                _ => "nothing newer".to_string(),
            };
            json!({"pc": n.name, "ring": ring, "running": cur, "newest": newest, "state": state})
        })
        .collect()
}

/// What Box Health says about updates, once PCs are enrolled.
pub fn coverage(root: &Path) -> Option<(&'static str, &'static str, String)> {
    let st = load(root);
    let nodes = all_nodes(root);
    if nodes.is_empty() {
        return None;
    }
    let v = newest(&st)?;
    let (on, total) = counts(&st, &v);
    let live = match st["versions"][&v]["red"].as_object() {
        Some(r) if st["versions"][&v]["go"] != json!(true) => format!("Version {v} is stopped: {}. {on} of {total} PCs run it.", word(&r["line"], 200)),
        _ if st["paused"] == json!(true) => format!("PC updates are paused. {on} of {total} PCs run {v}."),
        _ => format!("{on} of {total} PCs run {v}."),
    };
    Some(("Updates and patching", "partly", format!("Ergon updates itself, and every enrolled PC in rings: administrators' PCs and named pilots first, everyone else after the first ring has run the new version cleanly for {} hours, a few PCs at a time. A PC that has to put the old version back stops the rest. {live} The operating system underneath is not patched by Ergon.", soak() / HOUR)))
}

// ---------------------------------------------------------------------------------------------------------------------
// Asking, in plain words (an IT desk change: kind "rings")
// ---------------------------------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Setup {
    pub summary: String,
    pub yes: String,
    pub lines: Vec<Line>,
}

/// One of three asks: who the pilots are, pause or resume PC updates, or go ahead with a stopped version.
pub fn canonical(root: &Path, requester: &str, input: &Value) -> Result<Value, String> {
    let mut p = json!({"kind": "rings", "requested_by": requester});
    if let Some(names) = input["pilots"].as_array() {
        let nodes = all_nodes(root);
        let mut ids = Vec::new();
        for name in names.iter().filter_map(Value::as_str) {
            let low = name.trim().to_ascii_lowercase();
            let hits: Vec<&DesktopNode> = match nodes.iter().filter(|n| n.name.to_ascii_lowercase() == low).collect::<Vec<_>>() {
                exact if !exact.is_empty() => exact,
                _ => nodes.iter().filter(|n| !low.is_empty() && n.name.to_ascii_lowercase().contains(&low)).collect(),
            };
            match hits.as_slice() {
                [one] => ids.push(one.id.clone()),
                [] => return Err(format!("no PC is called '{name}'. The PCs are: {}", nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "))),
                many => return Err(format!("'{name}' fits several PCs: {}. Which one?", many.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "))),
            }
        }
        ids.sort();
        ids.dedup();
        p["pilots"] = json!(ids);
    } else if let Some(pause) = input["pause"].as_bool() {
        p["pause"] = json!(pause);
    } else if let Some(v) = version(&input["go"]) {
        p["go"] = json!(v);
    } else {
        return Err("rings needs one of: pilots (PC names), pause (true or false), or go (a version number)".to_string());
    }
    Ok(p)
}

fn names_of(root: &Path, ids: &[Value]) -> Vec<String> {
    let nodes = all_nodes(root);
    ids.iter().filter_map(Value::as_str).filter_map(|id| nodes.iter().find(|n| n.id == id)).map(|n| n.name.clone()).collect()
}

pub fn plan(root: &Path, p: &Value) -> Result<Setup, String> {
    if let Some(ids) = p["pilots"].as_array() {
        let names = names_of(root, ids);
        let lines = vec![
            ("pilots", if names.is_empty() { "No named pilots: only the administrators' own PCs update first".to_string() } else { format!("{} take a new version first, with the administrators' own PCs", names.join(", ")) }, false),
            ("rest", format!("Everyone else gets it after the first ring has run it cleanly for {} hours", soak() / HOUR), false),
        ];
        return Ok(Setup { summary: "Choose which PCs update first".to_string(), yes: "Use these pilots".to_string(), lines });
    }
    if let Some(pause) = p["pause"].as_bool() {
        let (summary, yes, line) = if pause {
            ("Pause PC updates", "Pause updates", "No PC is told to update until you resume. PCs already updating finish, and each can still go back by itself")
        } else {
            ("Resume PC updates", "Resume updates", "PCs are told to update again, first ring first")
        };
        return Ok(Setup { summary: summary.to_string(), yes: yes.to_string(), lines: vec![("pause", line.to_string(), false)] });
    }
    let v = word(&p["go"], 20);
    let red = load(root)["versions"][&v]["red"].clone();
    if !red.is_object() {
        return Err(format!("version {v} was not stopped, so there is nothing to go ahead with"));
    }
    let line = format!("Tell every PC to take {v}, a few at a time, even though {}. Each PC keeps the old version and goes back to it by itself if {v} does not start", word(&red["line"], 200));
    Ok(Setup { summary: format!("Update everyone to {v} anyway"), yes: "Update everyone anyway".to_string(), lines: vec![("go", line, false)] })
}

pub fn apply(root: &Path, p: &Value) -> Result<String, String> {
    plan(root, p)?;
    Ok(edit(root, |st| {
        if let Some(ids) = p["pilots"].as_array() {
            st["first"] = json!(ids);
            format!("{} update first", if ids.is_empty() { "Only the administrators' PCs".to_string() } else { format!("{} and the administrators' PCs", names_of(root, ids).join(", ")) })
        } else if let Some(pause) = p["pause"].as_bool() {
            st["paused"] = json!(pause);
            if pause { "PC updates are paused".to_string() } else { "PC updates are on again".to_string() }
        } else {
            let v = word(&p["go"], 20);
            st["versions"][&v]["go"] = json!(true);
            format!("Every PC will be told to take {v}, a few at a time")
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ergon-rings-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn pc(id: &str, current: &str, latest: &str) -> Value {
        json!({"service": "up", "current": current, "latest": latest, "on_trial": false, "staged": null, "name": id, "at": 1})
    }

    #[test]
    fn the_last_ring_waits_for_the_first_to_run_the_version_cleanly_and_a_red_version_waits_for_nobody() {
        let ring: HashSet<String> = ["a".to_string()].into();
        let mut st = json!({"pcs": {"a": pc("a", "1.0.0", "1.1.0"), "b": pc("b", "1.0.0", "1.1.0")}});
        assert!(!last_ring_open(&st, "1.1.0", &ring, 100, 50), "nobody has run it yet");
        st["versions"]["1.1.0"]["kept"]["a"] = json!(10);
        assert!(!last_ring_open(&st, "1.1.0", &ring, 40, 50), "not long enough");
        assert!(last_ring_open(&st, "1.1.0", &ring, 60, 50));
        st["versions"]["1.1.0"]["kept"] = json!({"b": 10});
        assert!(!last_ring_open(&st, "1.1.0", &ring, 600, 50), "a PC of the last ring says nothing about the first");
        assert!(last_ring_open(&st, "1.1.0", &HashSet::new(), 0, 50), "no first ring, nothing to wait for");
        st["versions"]["1.1.0"]["go"] = json!(true);
        assert!(last_ring_open(&st, "1.1.0", &ring, 0, 50), "an administrator said go");
    }

    #[test]
    fn the_newest_version_is_the_highest_any_pc_knows_and_numbers_compare_as_numbers() {
        let st = json!({"pcs": {"a": pc("a", "0.9.0", "0.10.0"), "b": pc("b", "0.10.0", "0.10.0")}});
        assert_eq!(newest(&st).as_deref(), Some("0.10.0"));
        assert_eq!(newest(&json!({})), None);
        assert!(version(&json!("1.2.3")).is_some() && version(&json!("1.2")).is_none() && version(&json!("1.2.3-rc")).is_none());
    }

    #[test]
    fn a_node_agent_older_than_the_ergon_beside_it_starts_over_once_that_ergon_is_settled() {
        let up = |cur: &str, trial: bool, staged: Value| json!({"service": "up", "current": cur, "on_trial": trial, "staged": staged});
        assert!(stale("0.51.10", &up("0.52.0", false, Value::Null)));
        assert!(!stale("0.52.0", &up("0.52.0", false, Value::Null)));
        assert!(!stale("0.51.10", &up("0.52.0", true, Value::Null)), "still on trial: it may yet go back");
        assert!(!stale("0.51.10", &up("0.52.0", false, json!("0.52.1"))));
        assert!(!stale("0.52.0", &up("0.51.10", false, Value::Null)), "an older Ergon beside it is not a reason to restart");
        assert!(!stale("0.51.10", &json!({"service": "down"})));
    }

    #[test]
    fn a_report_notes_a_clean_run_and_a_put_back_version_once() {
        let root = temp("report");
        let node = DesktopNode { id: "n1".into(), name: "RAY-PC".into(), owner_person_id: "p1".into(), os: "windows".into(), arch: "x86_64".into(), status: "online".into(), driver: "auto".into(), paired_ms: 0, last_seen_ms: 0, capabilities: vec![], pubkey_hex: None, x25519_pubkey_hex: None, remote_active: false, lease_holder: None, latency_ms: None, sim_state: Default::default() };
        let said = |current: &str, undone: Value, trial: bool| json!({"service": "up", "current": current, "undone": undone, "on_trial": trial, "available": true, "latest": "0.52.0", "staged": null});
        on_report(&root, &node, &said("0.52.0", Value::Null, true));
        assert!(load(&root)["versions"]["0.52.0"]["kept"].is_null(), "on trial is not yet kept");
        on_report(&root, &node, &said("0.52.0", Value::Null, false));
        let first = load(&root)["versions"]["0.52.0"]["kept"]["n1"].clone();
        assert!(first.is_u64());
        on_report(&root, &node, &said("0.52.0", Value::Null, false));
        assert_eq!(load(&root)["versions"]["0.52.0"]["kept"]["n1"], first, "the first clean moment counts");
        on_report(&root, &node, &said("0.51.10", json!("0.52.1"), false));
        let red = load(&root)["versions"]["0.52.1"]["red"].clone();
        assert_eq!(red["pc"], "RAY-PC");
        assert!(red["line"].as_str().unwrap().contains("went back to 0.51.10"), "{red}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pilots_are_named_by_pc_and_a_mistake_says_which_pcs_exist() {
        let root = temp("pilots");
        assert!(canonical(&root, "a", &json!({"pilots": ["NOPE"]})).unwrap_err().contains("no PC is called 'NOPE'"));
        assert!(canonical(&root, "a", &json!({})).unwrap_err().contains("needs one of"));
        let go = canonical(&root, "a", &json!({"go": "0.52.1"})).unwrap();
        assert!(plan(&root, &go).unwrap_err().contains("was not stopped"));
        edit(&root, |st| st["versions"]["0.52.1"]["red"] = json!({"pc": "RAY-PC", "line": "RAY-PC went back to 0.52.0", "ms": 1}));
        assert!(plan(&root, &go).unwrap().lines[0].1.contains("RAY-PC went back"));
        assert_eq!(apply(&root, &go).unwrap(), "Every PC will be told to take 0.52.1, a few at a time");
        assert_eq!(load(&root)["versions"]["0.52.1"]["go"], true);
        let pause = canonical(&root, "a", &json!({"pause": true})).unwrap();
        apply(&root, &pause).unwrap();
        assert_eq!(load(&root)["paused"], true);
        let _ = std::fs::remove_dir_all(&root);
    }
}
