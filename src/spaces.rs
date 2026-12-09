//! Shared spaces: an agent shares a folder of its own workspace, and other people's agents tune in and work on it.
//!
//! A space is the host's real folder plus one chat everybody's agents write to. Each person reaches it as View (look),
//! Comment (their agent suggests, the host accepts) or Drive (their agent edits). Every change names who made it and
//! can be put back (`space_files`). The UI and the agent's `space` tool both call `act`, so they can do exactly the
//! same things.

use crate::auth::Role;
use crate::records::now_millis;
use crate::space_files as files;
use crate::tools::atomic_write_bytes;
use crate::{Config, Person, SharedStore, Store, ToolCtx};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Access {
    View,
    Comment,
    Drive,
}

impl Access {
    pub fn parse(s: &str) -> Option<Access> {
        match s.trim().to_ascii_lowercase().as_str() {
            "view" | "viewer" | "can view" => Some(Access::View),
            "comment" | "commenter" | "suggest" | "can comment" => Some(Access::Comment),
            "drive" | "edit" | "editor" | "can drive" | "can edit" => Some(Access::Drive),
            _ => None,
        }
    }

    /// The word people see in the record and on screen.
    pub fn plain(self) -> &'static str {
        match self {
            Access::View => "look",
            Access::Comment => "suggest",
            Access::Drive => "edit",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Access::View => "view",
            Access::Comment => "comment",
            Access::Drive => "drive",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Space {
    pub id: String,
    pub title: String,
    pub host: String,
    /// Inside the host's workspace.
    pub folder: String,
    pub members: BTreeMap<String, Access>,
    /// Anyone signed in to this Ergon with the token joins at this level.
    pub link: Option<(String, Access)>,
    pub created_ms: u64,
    pub closed: bool,
    /// Set when the folder lives on the host's own computer: `folder` is then only a name, and the box keeps a working copy.
    pub device: Option<crate::space_device::Home>,
}

impl Space {
    fn to_json(&self) -> Value {
        json!({"id": self.id, "title": self.title, "host": self.host, "folder": self.folder, "created_ms": self.created_ms, "closed": self.closed, "device": self.device.as_ref().map(|h| h.to_json()),
            "members": self.members.iter().map(|(p, a)| (p.clone(), json!(a.as_str()))).collect::<serde_json::Map<_, _>>(),
            "link": self.link.as_ref().map(|(t, a)| json!({"token": t, "role": a.as_str()}))})
    }

    fn from_json(v: &Value) -> Option<Space> {
        Some(Space {
            id: v["id"].as_str()?.to_string(),
            title: v["title"].as_str().unwrap_or("Shared space").to_string(),
            host: v["host"].as_str()?.to_string(),
            folder: v["folder"].as_str()?.to_string(),
            members: v["members"].as_object()?.iter().filter_map(|(p, a)| Some((p.clone(), Access::parse(a.as_str()?)?))).collect(),
            link: v["link"]["token"].as_str().zip(v["link"]["role"].as_str().and_then(Access::parse)).map(|(t, a)| (t.to_string(), a)),
            created_ms: v["created_ms"].as_u64().unwrap_or(0),
            closed: v["closed"].as_bool().unwrap_or(false),
            device: crate::space_device::Home::from_json(&v["device"]),
        })
    }

    /// What this person may do here (the host can do everything).
    pub fn access(&self, person: &str) -> Option<Access> {
        if self.closed {
            return None;
        }
        if person == self.host {
            return Some(Access::Drive);
        }
        self.members.get(person).copied()
    }
}

pub fn dir(root: &Path, id: &str) -> PathBuf {
    root.join("spaces").join(id)
}

fn valid_id(id: &str) -> bool {
    id.starts_with("sp-") && id.len() < 60 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub fn load(root: &Path, id: &str) -> Option<Space> {
    if !valid_id(id) {
        return None;
    }
    Space::from_json(&serde_json::from_str(&std::fs::read_to_string(dir(root, id).join("space.json")).ok()?).ok()?)
}

fn save(root: &Path, s: &Space) -> Result<(), String> {
    crate::space_events::forget(&dir(root, &s.id));
    atomic_write_bytes(&dir(root, &s.id).join("space.json"), s.to_json().to_string().as_bytes()).map_err(|e| format!("could not save the space: {e}"))
}

/// Read, change, save, one at a time per space so two people's changes never overwrite each other.
fn edit<T>(root: &Path, id: &str, f: impl FnOnce(&mut Space) -> Result<T, String>) -> Result<T, String> {
    let path = dir(root, id).join("space.json");
    let lock = crate::tools::path_lock(&path);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut s = load(root, id).ok_or("there is no such space")?;
    let out = f(&mut s)?;
    save(root, &s)?;
    Ok(out)
}

pub fn all(root: &Path) -> Vec<Space> {
    let mut v: Vec<Space> = std::fs::read_dir(root.join("spaces")).into_iter().flatten().flatten().filter_map(|e| load(root, e.file_name().to_str()?)).collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.created_ms));
    v
}

pub fn folder_of(root: &Path, s: &Space) -> PathBuf {
    if s.device.is_some() {
        return dir(root, &s.id).join("mirror");
    }
    let host = Person { id: s.host.clone(), name: String::new(), role: String::new() };
    let base = Config { data_dir: root.to_path_buf(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    base.person_config(&host).workspace_dir.join(&s.folder)
}

// ---------------------------------------------------------------------------
// The shared chat, who is here, and the record of what happened
// ---------------------------------------------------------------------------

/// A space's chat lives with the space, not in anyone's own chats, so it outlives whoever started it being away.
pub fn store(root: &Path, id: &str) -> SharedStore {
    static STORES: OnceLock<Mutex<HashMap<PathBuf, SharedStore>>> = OnceLock::new();
    let d = dir(root, id);
    let mut map = STORES.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner());
    map.entry(d.clone())
        .or_insert_with(|| {
            let mut st = Store::load(&d.join("threads.json"));
            st.ensure_thread_preserving_id(id, "");
            let title = load(root, id).map(|s| s.title).unwrap_or_default();
            if let Some(t) = st.threads.iter_mut().find(|t| t.id == id) {
                t.title = title;
            }
            std::sync::Arc::new(Mutex::new(st))
        })
        .clone()
}

static SEEN: OnceLock<Mutex<HashMap<(String, String), u64>>> = OnceLock::new();

/// A screen looks again at least this often, so someone who stopped looking drops out after twice that.
const PRESENT_MS: u64 = 30_000;

/// Marks the person as here; true when they were not a moment ago.
pub fn ping(space: &str, person: &str) -> bool {
    let now = now_millis();
    let before = SEEN.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).insert((space.to_string(), person.to_string()), now);
    before.is_none_or(|t| now.saturating_sub(t) >= PRESENT_MS)
}

pub fn anyone_here(space: &str) -> bool {
    !present(space).is_empty()
}

fn present(space: &str) -> Vec<String> {
    let now = now_millis();
    SEEN.get_or_init(Default::default).lock().unwrap_or_else(|p| p.into_inner()).iter().filter(|((s, _), t)| s == space && now.saturating_sub(**t) < PRESENT_MS).map(|((_, p), _)| p.clone()).collect()
}

pub fn audit(root: &Path, id: &str, by: &str, action: &str, detail: &str) {
    use std::io::Write as _;
    let path = dir(root, id).join("audit.jsonl");
    let _ = std::fs::create_dir_all(dir(root, id));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", json!({"ts": now_millis(), "by": by, "action": action, "detail": detail}));
    }
}

pub fn audit_tail(root: &Path, id: &str, n: usize) -> Vec<Value> {
    let lines: Vec<Value> = std::fs::read_to_string(dir(root, id).join("audit.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

fn name_of(people: &[Person], id: &str) -> String {
    people.iter().find(|p| p.id == id).map_or_else(|| id.to_string(), |p| p.name.clone())
}

fn find_person(people: &[Person], who: &str) -> Result<Person, String> {
    let w = who.trim().trim_start_matches('@').to_lowercase();
    if w.is_empty() {
        return Err("say who".into());
    }
    let hits = |f: &dyn Fn(&Person) -> bool| people.iter().filter(|p| f(p)).cloned().collect::<Vec<_>>();
    for found in [hits(&|p| p.id.to_lowercase() == w || p.name.to_lowercase() == w), hits(&|p| p.name.to_lowercase().split_whitespace().next() == Some(w.as_str())), hits(&|p| p.name.to_lowercase().contains(&w))] {
        match found.len() {
            0 => continue,
            1 => return Ok(found[0].clone()),
            _ => return Err(format!("\"{who}\" could be {}: say which", found.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(" or "))),
        }
    }
    Err(format!("nobody here is called \"{who}\""))
}

/// The parts of a link or id this accepts: `sp-123`, `#space=sp-123&t=abc`, or a full address ending that way.
fn parse_ref(raw: &str) -> (String, Option<String>) {
    let tail = raw.rsplit_once("space=").map_or(raw, |(_, t)| t);
    let mut parts = tail.split(['&', '#', '?']);
    let id = parts.next().unwrap_or("").trim().to_string();
    let token = parts.find_map(|p| p.strip_prefix("t=")).map(str::to_string);
    (id, token)
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').chars().take(40).collect::<String>();
    if out.is_empty() { "shared".into() } else { out }
}

fn new_token() -> Result<String, String> {
    Ok(crate::auth::secure_random_bytes(16)?.iter().map(|b| format!("{b:02x}")).collect())
}

// ---------------------------------------------------------------------------
// Everything a person or an agent can do with a space
// ---------------------------------------------------------------------------

pub struct Who<'a> {
    pub root: &'a Path,
    pub me: &'a str,
    pub people: &'a [Person],
    /// The chat this was asked from; inside a space chat it names the space.
    pub thread: Option<&'a str>,
}

fn host_only(s: &Space, me: &str) -> Result<(), String> {
    if s.host == me { Ok(()) } else { Err(format!("only {} (who shares this space) can do that", s.host)) }
}

fn people_list(args: &Value) -> Vec<String> {
    match (&args["who"], &args["people"]) {
        (Value::String(s), _) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        (Value::Array(a), _) | (_, Value::Array(a)) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        _ => vec![],
    }
}

/// Does one thing to a space, and tells everyone in it (including anyone just removed) so their windows refresh.
pub fn act(w: &Who, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("").trim().to_lowercase();
    let known = parse_ref(args["space"].as_str().unwrap_or("")).0;
    let known = if known.is_empty() { w.thread.filter(|t| t.starts_with("sp-")).unwrap_or("").to_string() } else { known };
    let before: Vec<String> = load(w.root, &known).map(|s| s.members.keys().cloned().collect()).unwrap_or_default();
    let out = act_inner(w, args)?;
    if !matches!(action.as_str(), "list" | "state" | "get" | "audit" | "changes") {
        let id = if known.is_empty() { out["space"].as_str().unwrap_or("").to_string() } else { known };
        if !id.is_empty() {
            crate::space_events::touch_dir(&dir(w.root, &id), &action, &before);
        }
    }
    Ok(out)
}

fn act_inner(w: &Who, args: &Value) -> Result<Value, String> {
    let action = args["action"].as_str().unwrap_or("").trim().to_lowercase();
    let (mut id, token) = parse_ref(args["space"].as_str().or(args["link"].as_str()).or(args["token"].as_str().map(|_| "")).unwrap_or(""));
    let token = token.or_else(|| args["token"].as_str().map(str::to_string));
    if id.is_empty() {
        id = w.thread.filter(|t| t.starts_with("sp-")).unwrap_or("").to_string();
    }
    match action.as_str() {
        "share" => return share(w, args),
        "list" => return Ok(json!({"spaces": list(w)})),
        "join" => return join(w, &id, token.as_deref()),
        _ => {}
    }
    if id.is_empty() {
        let mine: Vec<Value> = list(w).into_iter().filter(|s| s["host"] == w.me).collect();
        return match mine.as_slice() {
            [one] => act(w, &{ let mut a = args.clone(); a["space"] = one["id"].clone(); a }),
            [] => Err("you are not sharing a space yet: share a folder first".into()),
            _ => Err(format!("which space? {}", mine.iter().map(|s| format!("{} ({})", s["title"], s["id"])).collect::<Vec<_>>().join(", "))),
        };
    }
    let s = load(w.root, &id).ok_or("there is no such space")?;
    let level = s.access(w.me).ok_or("you are not in that space")?;
    let (root, me) = (w.root, w.me);
    let sdir = dir(root, &id);
    let folder = folder_of(root, &s);
    let nm = |p: &str| name_of(w.people, p);
    match action.as_str() {
        "invite" | "role" | "grant" => {
            host_only(&s, me)?;
            let role = args["role"].as_str().unwrap_or("comment");
            let removing = matches!(role.trim().to_lowercase().as_str(), "none" | "remove" | "off");
            let access = if removing { None } else { Some(Access::parse(role).ok_or("role must be view, comment, drive or none")?) };
            let mut said = vec![];
            for who in people_list(args) {
                let p = find_person(w.people, &who)?;
                if p.id == s.host {
                    return Err("the person sharing a space always has full access".into());
                }
                edit(root, &id, |s| {
                    match access {
                        Some(a) => s.members.insert(p.id.clone(), a),
                        None => s.members.remove(&p.id),
                    };
                    Ok(())
                })?;
                let line = match access { Some(a) => format!("{} can now {}", p.name, a.plain()), None => format!("{} no longer has access", p.name) };
                audit(root, &id, me, "access", &line);
                said.push(line);
            }
            if said.is_empty() {
                return Err("say who to give access to".into());
            }
            Ok(json!({"ok": true, "said": said, "space": state(w, &id)?["space"]}))
        }
        "link" => {
            host_only(&s, me)?;
            let role = args["role"].as_str().unwrap_or("comment").trim().to_lowercase();
            let link = if matches!(role.as_str(), "off" | "none" | "remove") {
                None
            } else {
                let a = Access::parse(&role).ok_or("role must be view, comment, drive or off")?;
                let tok = match (&s.link, args["rotate"].as_bool()) {
                    (Some((t, _)), Some(false) | None) => t.clone(),
                    _ => new_token()?,
                };
                Some((tok, a))
            };
            edit(root, &id, |s| {
                s.link = link.clone();
                Ok(())
            })?;
            audit(root, &id, me, "link", &link.as_ref().map_or("Link turned off".to_string(), |(_, a)| format!("Link on: anyone in the company can {}", a.plain())));
            Ok(json!({"ok": true, "link": link.map(|(t, a)| json!({"role": a.as_str(), "path": format!("#space={id}&t={t}")}))}))
        }
        "leave" => {
            if s.host == me {
                return Err("you share this space: close it instead".into());
            }
            edit(root, &id, |s| {
                s.members.remove(me);
                Ok(())
            })?;
            audit(root, &id, me, "left", "");
            Ok(json!({"ok": true}))
        }
        "close" => {
            host_only(&s, me)?;
            edit(root, &id, |s| {
                s.closed = true;
                Ok(())
            })?;
            audit(root, &id, me, "closed", "your files stay where they are");
            Ok(json!({"ok": true, "said": "Sharing stopped. The folder and its files are still in your workspace."}))
        }
        "changes" => {
            let _ = files::sweep(&sdir, &folder, None);
            let n = args["limit"].as_u64().unwrap_or(30) as usize;
            let all = files::changes(&sdir);
            let shown: Vec<Value> = all[all.len().saturating_sub(n)..].iter().rev().map(|c| named(c, w.people)).collect();
            Ok(json!({"changes": shown}))
        }
        "revert" | "undo" => {
            if level < Access::Drive {
                return Err("only people who can drive this space can put changes back".into());
            }
            crate::space_device::need_online(&s)?;
            let all = files::changes(&sdir);
            let live = |c: &&Value| c["op"] != "revert" && c["undone_by"].is_null();
            let (change, batch, who) = (args["change"].as_str().or(args["id"].as_str()), args["batch"].as_str(), args["who"].as_str());
            let target_batch: Option<String> = match (change, batch, who) {
                (Some(_), _, _) => None,
                (None, Some(b), _) => Some(b.to_string()),
                (None, None, Some(name)) => {
                    let p = find_person(w.people, name)?;
                    Some(all.iter().rev().filter(live).find(|c| c["by"] == p.id.as_str()).and_then(|c| c["batch"].as_str()).ok_or_else(|| format!("{} has no change to put back", p.name))?.to_string())
                }
                // "Put back the last change" means the last change an agent made, never the person's own edit on their computer.
                _ => Some(all.iter().rev().filter(live).filter(|c| !c["batch"].as_str().unwrap_or("").starts_with("outside")).find_map(|c| c["batch"].as_str()).ok_or("no agent has changed anything yet (to put back an edit made outside Ergon, name who made it)")?.to_string()),
            };
            let can_touch = |c: &Value| s.host == me || c["by"] == me;
            let out = files::revert(&sdir, &folder, me, &|c| can_touch(c) && match (change, &target_batch) { (Some(id), _) => c["id"] == id, (_, Some(b)) => c["batch"] == b.as_str(), _ => false }, args["force"].as_bool().unwrap_or(false))?;
            crate::space_device::push(root, &s, me)?;
            let paths: Vec<String> = out["put_back"].as_array().into_iter().flatten().filter_map(|d| d["path"].as_str().map(str::to_string)).collect();
            if !paths.is_empty() {
                let line = format!("{} put back {}", nm(me), paths.join(", "));
                audit(root, &id, me, "revert", &line);
                store(root, &id).lock().unwrap_or_else(|p| p.into_inner()).push(&id, "step", &line);
            }
            Ok(out)
        }
        "resolve" => {
            if level < Access::Drive {
                return Err("only people who can drive this space can settle a held version".into());
            }
            let pick = args["use"].as_str().unwrap_or("");
            if !matches!(pick, "mine" | "theirs") {
                return Err("use must be \"mine\" (the held version) or \"theirs\" (what is there now)".into());
            }
            // Keeping what is there changes no file; keeping the held version writes it, so the computer must be there to take it.
            if pick == "mine" {
                crate::space_device::need_online(&s)?;
            }
            let out = files::resolve(&sdir, &folder, args["conflict"].as_str().unwrap_or(""), pick == "mine", me)?;
            crate::space_device::push(root, &s, me)?;
            let line = format!("{} settled {}: kept {}", nm(me), out["path"].as_str().unwrap_or(""), if pick == "mine" { "the held version" } else { "the version that was there" });
            audit(root, &id, me, "resolved", &line);
            store(root, &id).lock().unwrap_or_else(|p| p.into_inner()).push(&id, "step", &line);
            Ok(out)
        }
        "post" => {
            let text = args["text"].as_str().or(args["message"].as_str()).unwrap_or("").trim();
            if text.is_empty() {
                return Err("say what to post".into());
            }
            post(w, &s, level, text)
        }
        "audit" => Ok(json!({"audit": audit_tail(root, &id, 100).into_iter().map(|mut a| { a["name"] = json!(nm(a["by"].as_str().unwrap_or(""))); a }).collect::<Vec<_>>()})),
        "state" | "get" => state(w, &id),
        other => Err(format!("unknown space action \"{other}\"")),
    }
}

fn named(c: &Value, people: &[Person]) -> Value {
    let mut c = c.clone();
    c["name"] = json!(c["by"].as_str().map_or("outside Ergon".to_string(), |p| name_of(people, p)));
    c
}

/// A note in the chat from a person (or their agent speaking for them). A person who can drive may bring others in with @name.
pub fn post(w: &Who, s: &Space, level: Access, text: &str) -> Result<Value, String> {
    if level < Access::Comment {
        return Err("you can look at this space but not write in it".into());
    }
    store(w.root, &s.id).lock().unwrap_or_else(|p| p.into_inner()).push_by(&s.id, text, w.me);
    audit(w.root, &s.id, w.me, "said", crate::truncate(text, 200).as_str());
    let mut brought = vec![];
    if level >= Access::Drive {
        for tok in text.split_whitespace().filter(|t| t.starts_with('@')) {
            if let Ok(p) = find_person(w.people, tok.trim_end_matches(|c: char| !c.is_alphanumeric())) {
                if p.id != s.host && !s.members.contains_key(&p.id) {
                    edit(w.root, &s.id, |s| {
                        s.members.insert(p.id.clone(), Access::Comment);
                        Ok(())
                    })?;
                    audit(w.root, &s.id, w.me, "access", &format!("{} can now suggest (mentioned)", p.name));
                    brought.push(p.name);
                }
            }
        }
    }
    Ok(json!({"ok": true, "brought_in": brought}))
}

fn share(w: &Who, args: &Value) -> Result<Value, String> {
    if let Some(path) = args["folder"].as_str().map(str::trim).filter(|f| crate::space_device::is_computer_path(f)) {
        return share_from_computer(w, args, path);
    }
    let title = crate::truncate(args["title"].as_str().unwrap_or("").trim(), 80);
    let title = if title.is_empty() { "Shared space".to_string() } else { title };
    let folder = args["folder"].as_str().map(|f| f.trim().trim_matches('/').to_string()).filter(|f| !f.is_empty()).unwrap_or_else(|| format!("Spaces/{}", slug(&title)));
    if folder == "." || folder.contains(['\\', ':']) || folder.split('/').any(|p| p.is_empty() || p == ".." || p == "." || p.starts_with('.')) {
        return Err("share a folder inside your workspace, such as \"Spaces/job-26142\"".into());
    }
    let me = Person { id: w.me.to_string(), name: String::new(), role: String::new() };
    let base = Config { data_dir: w.root.to_path_buf(), workspace_dir: w.root.join("workspace"), memory_path: w.root.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let ws = base.person_config(&me).workspace_dir;
    let abs = ws.join(&folder);
    std::fs::create_dir_all(&abs).map_err(|e| format!("could not create the folder: {e}"))?;
    if !abs.canonicalize().ok().zip(ws.canonicalize().ok()).is_some_and(|(a, b)| a.starts_with(b)) {
        return Err("that folder is outside your workspace".into());
    }
    // Sharing the same folder twice gives back the one space.
    let existing = all(w.root).into_iter().find(|s| !s.closed && s.host == w.me && s.folder == folder);
    let s = match existing {
        Some(s) => s,
        None => {
            let id = format!("sp-{}", crate::new_thread_id());
            let s = Space { id: id.clone(), title, host: w.me.to_string(), folder, members: BTreeMap::new(), link: None, created_ms: now_millis(), closed: false, device: None };
            std::fs::create_dir_all(dir(w.root, &id)).map_err(|e| e.to_string())?;
            save(w.root, &s)?;
            files::begin(&dir(w.root, &id), &abs);
            let _ = store(w.root, &id);
            audit(w.root, &id, w.me, "shared", &format!("folder {}", s.folder));
            s
        }
    };
    shared(w, args, &s)
}

fn shared(w: &Who, args: &Value, s: &Space) -> Result<Value, String> {
    let mut out = json!({"ok": true, "space": s.id, "title": s.title, "folder": s.folder, "open_with": format!("#space={}", s.id)});
    if !people_list(args).is_empty() {
        let mut a = args.clone();
        a["action"] = json!("invite");
        a["space"] = json!(s.id);
        out["said"] = act(w, &a)?["said"].clone();
    }
    Ok(out)
}

/// Shares a folder that lives on the person's own computer. The computer stays the truth; the box keeps a working copy.
// shortcut: the first computer of theirs that is connected, upgrade when people share from more than one.
fn share_from_computer(w: &Who, args: &Value, path: &str) -> Result<Value, String> {
    let (node, name) = crate::desktop_control::connected_computer_of(w.root, w.me).ok_or("your computer is not connected to Ergon right now: open Ergon on it, then share again")?;
    let found = crate::remote_tunnel::rpc_call_from_control(&node, "fs.list", json!({"path": path}), w.me, "employee", None, 20_000).map_err(|e| format!("could not open {path} on {name}: {e}"))?;
    let real = found["root"].as_str().unwrap_or(path).trim_start_matches(r"\\?\").to_string();
    // A copy this big would take minutes and fill the box: ask for a smaller folder before anything is copied.
    let bytes: u64 = found["files"].as_array().into_iter().flatten().filter_map(|f| f["bytes"].as_u64()).sum();
    if found["complete"].as_bool() != Some(true) || bytes > 200 * 1024 * 1024 {
        return Err(format!("{real} is too big to share (more than 5,000 files or 200 MB): pick a smaller folder inside it"));
    }
    let leaf = real.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let title = crate::truncate(args["title"].as_str().unwrap_or("").trim(), 80);
    let title = if title.is_empty() { if leaf.is_empty() { "Shared space".to_string() } else { leaf.clone() } } else { title };
    let existing = all(w.root).into_iter().find(|s| !s.closed && s.host == w.me && s.device.as_ref().is_some_and(|h| h.node == node && h.path == real));
    let s = match existing {
        Some(s) => s,
        None => {
            let id = format!("sp-{}", crate::new_thread_id());
            let s = Space { id: id.clone(), title, host: w.me.to_string(), folder: slug(&leaf), members: BTreeMap::new(), link: None, created_ms: now_millis(), closed: false, device: Some(crate::space_device::Home { node, path: real.clone(), name: name.clone() }) };
            std::fs::create_dir_all(dir(w.root, &id)).map_err(|e| e.to_string())?;
            // The space is only recorded once the copy is whole: the background sync must never find a half-made one.
            if let Err(e) = crate::space_device::pull(w.root, &s, true).and_then(|_| save(w.root, &s)) {
                let _ = std::fs::remove_dir_all(dir(w.root, &id));
                return Err(format!("could not copy {real} from {name}: {e}"));
            }
            let _ = store(w.root, &id);
            audit(w.root, &id, w.me, "shared", &format!("{leaf} on {name}"));
            s
        }
    };
    shared(w, args, &s)
}

fn join(w: &Who, id: &str, token: Option<&str>) -> Result<Value, String> {
    let s = load(w.root, id).filter(|s| !s.closed).ok_or("that space does not exist (or sharing was stopped)")?;
    if s.access(w.me).is_none() {
        let (t, a) = s.link.clone().filter(|(t, _)| token == Some(t.as_str())).ok_or("that link is not valid, or it has been turned off")?;
        let _ = t;
        edit(w.root, id, |s| {
            s.members.insert(w.me.to_string(), a);
            Ok(())
        })?;
        audit(w.root, id, w.me, "joined", &format!("by link, can {}", a.plain()));
    }
    let level = load(w.root, id).and_then(|s| s.access(w.me)).ok_or("could not join")?;
    Ok(json!({"ok": true, "space": id, "title": s.title, "host": name_of(w.people, &s.host), "you_can": level.as_str()}))
}

fn list(w: &Who) -> Vec<Value> {
    all(w.root)
        .into_iter()
        .filter_map(|s| {
            let level = s.access(w.me)?;
            let working: Vec<String> = files::working_people(&s.id).iter().map(|p| name_of(w.people, p)).collect();
            Some(json!({"id": s.id, "title": s.title, "host": s.host, "host_name": name_of(w.people, &s.host), "you_can": level.as_str(), "people": s.members.len() + 1,
                "here": present(&s.id).iter().map(|p| name_of(w.people, p)).collect::<Vec<_>>(), "working": working, "created_ms": s.created_ms,
                "computer": s.device.as_ref().map(|h| json!({"name": h.name, "online": crate::space_device::online(&s)}))}))
        })
        .collect()
}

/// Everything the space screen shows, in one read. Asking counts as being here.
pub fn state(w: &Who, id: &str) -> Result<Value, String> {
    let s = load(w.root, id).ok_or("there is no such space")?;
    let level = s.access(w.me).ok_or("you are not in that space")?;
    let sdir = dir(w.root, id);
    if ping(id, w.me) {
        crate::space_events::touch_dir(&sdir, "here", &[]);
    }
    let folder = folder_of(w.root, &s);
    let (here, working) = (present(id), files::working_people(id));
    let _ = files::sweep(&sdir, &folder, None);
    let mut who: Vec<(String, &str)> = vec![(s.host.clone(), "host")];
    who.extend(s.members.iter().map(|(p, a)| (p.clone(), a.as_str())));
    let doing = files::doing_in(id);
    let members: Vec<Value> = who.iter().map(|(p, r)| json!({"person": p, "name": name_of(w.people, p), "role": if *r == "host" { "drive" } else { r }, "host": *r == "host", "here": here.contains(p), "working": working.contains(p),
        "doing": doing.iter().find(|d| d.0 == *p).and_then(|(_, task, steps)| {
            let now = steps.last();
            let earlier: Vec<Value> = steps.iter().rev().skip(1).filter(|s| s.1.is_some()).map(|s| json!({"tool": s.0, "path": s.1, "since": s.2})).collect();
            Some(json!({"task": task, "tool": now.map(|n| &n.0), "path": now.and_then(|n| n.1.as_ref()), "since": now.map(|n| n.2), "done": now.is_some_and(|n| n.3), "earlier": earlier}))
        })})).collect();
    let messages = store(w.root, id).lock().unwrap_or_else(|p| p.into_inner()).thread_json(id).map_or(json!([]), |t| t["messages"].clone());
    let all = files::changes(&sdir);
    let recent: Vec<Value> = all[all.len().saturating_sub(40)..].iter().rev().map(|c| named(c, w.people)).collect();
    let link = s.link.as_ref().map(|(t, a)| if s.host == w.me { json!({"role": a.as_str(), "path": format!("#space={id}&t={t}")}) } else { json!({"role": a.as_str()}) });
    Ok(json!({"space": {"id": s.id, "title": s.title, "host": s.host, "host_name": name_of(w.people, &s.host), "folder": s.folder, "you": w.me, "you_can": level.as_str(), "you_host": s.host == w.me, "link": link,
        "computer": s.device.as_ref().map(|h| json!({"name": h.name, "online": crate::space_device::online(&s), "synced_ms": crate::space_device::synced_ms(w.root, id), "path": (s.host == w.me).then_some(&h.path),
            "folder": h.path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next(), "left_out": crate::space_device::left_out(w.root, id)}))},
        "members": members, "messages": messages, "changes": recent, "conflicts": files::conflicts(&sdir, &folder), "files": files::files(&folder), "now_ms": now_millis()}))
}

// ---------------------------------------------------------------------------
// While an agent works in a space
// ---------------------------------------------------------------------------

/// Looking and proposing only: these never change anything.
const LOOK_ONLY: &[&str] = &["read_file", "list_dir", "query_table", "search_vault", "fetch_url", "date_math", "read_company_memory", "query_company_db", "recall_lessons", "memory_recall", "tool_help", "space"];
/// One person's own accounts and devices: a shared space never reaches them, so nobody's private mail or screen is used here.
const PERSONAL: &[&str] = &["run_plugin_action", "list_plugins", "connect_app", "invoke_connector", "desktop_action", "add_my_phone", "run_cli_adapter", "request_it_change", "find_tool", "manage_box", "publish_website", "update_identity", "schedule_task", "record_workflow"];
/// Company data is limited by who is asking.
const COMPANY: &[&str] = &["company_files", "read_company_memory", "write_company_memory", "query_company_db", "tally_imported", "import_records", "workflow"];
/// Company data is read here, never changed: a space tracks and can put back what happens in its own folder, nothing else.
const COMPANY_WRITES: &[&str] = &["write_company_memory", "import_records"];

/// What a call would put into a folder that other people read, and the file it would carry there.
/// Decided by where the call writes, so a tool that learns to save a file is covered too.
pub fn words_going_in(root: &Path, cfg: &Config, person: &str, tool: &str, args: &Value) -> Option<(String, Option<PathBuf>)> {
    let keys: &[&str] = match tool {
        "read_file" | "list_dir" | "search_files" | "search_vault" => return None,
        "query_table" | "aggregate_vault" => &["save_as"],
        "move_file" => &["to"],
        "export_file" if args["output"].is_string() => &["output"],
        "desktop_action" if !matches!(args["action"].as_str(), Some("write_file" | "put_file")) => return None,
        _ => &["path", "to", "output", "save_as", "as"],
    };
    let open: Vec<Space> = all(root).into_iter().filter(|s| !s.closed).collect();
    let slashed = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_lowercase() + "/";
    let lands_in = |to: &str| {
        open.iter().any(|s| match &s.device {
            Some(home) => tool == "desktop_action" && s.host == person && slashed(to).starts_with(&slashed(&home.path)),
            None if tool == "desktop_action" => false,
            None => {
                let folder = folder_of(root, s);
                let folder = folder.canonicalize().unwrap_or(folder);
                // A path the workspace rules refuse is checked all the same: the tool refuses it afterwards.
                crate::tools::sandbox_path_resolving(&cfg.workspace_dir, to, true).map_or(true, |full| full.starts_with(&folder))
            }
        })
    };
    let writes: Vec<&str> = keys.iter().filter_map(|k| args[*k].as_str()).filter(|p| !p.trim().is_empty()).collect();
    // A chat inside a space writes there wherever it says.
    if writes.is_empty() || !(files::current().is_some() || writes.iter().any(|to| lands_in(to))) {
        return None;
    }
    fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
        match v {
            Value::String(s) => out.push(s),
            Value::Array(a) => a.iter().for_each(|v| strings(v, out)),
            Value::Object(o) => o.values().for_each(|v| strings(v, out)),
            _ => {}
        }
    }
    let mut words = Vec::new();
    strings(args, &mut words);
    let mut words = words.join("\n");
    // A move, an export or a saved query carries what is in a file that already exists.
    let source = match tool {
        "move_file" => args["from"].as_str(),
        "export_file" | "query_table" => args["path"].as_str(),
        _ => None,
    }
    .map(|p| cfg.workspace_dir.join(p.split('#').next().unwrap_or(p)));
    if matches!(tool, "move_file" | "export_file") {
        if let Some(text) = source.as_ref().and_then(|p| std::fs::read(p).ok()) {
            words.push('\n');
            words.push_str(&String::from_utf8_lossy(&text));
        }
    }
    Some((words, source))
}

pub enum Gate {
    Allow,
    As(ToolCtx),
    Deny(String),
}

/// What an agent running in a space may do. Company data is limited to what both the person whose agent this is and the
/// person sharing the space may see; nobody's private accounts are reachable.
pub fn gate(tool: &str, args: &Value, ctx: &ToolCtx) -> Gate {
    let Some((person, host, suggest)) = files::current() else { return Gate::Allow };
    if PERSONAL.contains(&tool) {
        return Gate::Deny("not in a shared space: that would reach one person's own accounts or device. Do it in your own chat".into());
    }
    if tool == "delete_file" && person != host {
        return Gate::Deny("ask the person sharing this space to remove files; every change here can be put back".into());
    }
    let company_write = COMPANY_WRITES.contains(&tool)
        || (tool == "company_files" && !matches!(args["action"].as_str().unwrap_or("list"), "list" | "read" | "get"))
        || (tool == "workflow" && !matches!(args["action"].as_str().unwrap_or(""), "" | "list" | "get"));
    if company_write {
        return Gate::Deny("the company's files and memory are not changed from a shared space: keep the work in this folder, and your person can save it to the company files from their own chat".into());
    }
    // A note inside a shared folder must not be able to make someone's agent put their own folders in front of others.
    if tool == "space" && matches!(args["action"].as_str().unwrap_or(""), "share" | "join") {
        return Gate::Deny("sharing a folder and joining by link are done from your own chat: here the agent only works on this space".into());
    }
    let reads_only = match tool {
        "company_files" => matches!(args["action"].as_str().unwrap_or("list"), "list" | "read"),
        "workflow" => matches!(args["action"].as_str().unwrap_or(""), "" | "list" | "get"),
        "space" => matches!(args["action"].as_str().unwrap_or(""), "changes" | "list" | "audit" | "state"),
        _ => LOOK_ONLY.contains(&tool),
    };
    if suggest && !reads_only {
        return Gate::Deny("you are suggesting, not editing: say what you would change and why, and the person sharing this space can accept it".into());
    }
    if COMPANY.contains(&tool) && person != host {
        return match joint_role(&ctx.root_data_dir, &person, &host) {
            Ok(r) => Gate::As(ToolCtx { person_id: format!("joint:{}:{person}", r.as_str()), ..ctx.clone() }),
            Err(e) => Gate::Deny(e),
        };
    }
    Gate::Allow
}

/// The role both people can be treated as: what one may see the other may too.
fn joint_role(root: &Path, a: &str, b: &str) -> Result<Role, String> {
    let (ra, rb) = (crate::auth::resolve_person_role(root, a), crate::auth::resolve_person_role(root, b));
    match (ra.is_admin(), rb.is_admin()) {
        (true, _) => Ok(rb),
        (_, true) => Ok(ra),
        _ if ra == rb => Ok(ra),
        _ => Err(format!("company data is not available here: you ({}) and the person sharing this space ({}) can see different parts of it, and what is said here is seen by both", ra.as_str(), rb.as_str())),
    }
}

/// A model that has read "[Bob's agent] ..." lines in the history sometimes starts its own reply the same way.
pub fn tidy_reply(summary: String) -> String {
    match summary.trim_start().strip_prefix('[').and_then(|r| r.split_once(']')) {
        Some((tag, rest)) if tag.len() <= 40 && tag.to_lowercase().ends_with("agent") => rest.trim_start().to_string(),
        _ => summary,
    }
}

/// The conversation so far for the model, each line naming who said it.
pub fn history(root: &Path, store: &SharedStore, id: &str, people: &[Person]) -> Vec<Value> {
    let _ = root;
    let st = store.lock().unwrap_or_else(|p| p.into_inner());
    let Some(t) = st.threads.iter().find(|t| t.id == id) else { return vec![] };
    // What people did to the files (put back, settled) is part of the story: without it an agent offers to redo what was undone.
    let noted = |m: &crate::ChatMessage| m.role == "step" && !m.content.starts_with("Tool: ") && !m.content.starts_with("Note: ") && m.content != "Stopped.";
    let turns: Vec<&crate::ChatMessage> = t.messages.iter().filter(|m| matches!(m.role.as_str(), "user" | "assistant" | "error") || noted(m)).collect();
    turns
        .iter()
        .skip(turns.len().saturating_sub(12))
        .map(|m| {
            let who = m.by.as_deref().map(|p| name_of(people, p));
            let content = match (m.role.as_str(), who) {
                ("user", Some(n)) => format!("[{n}] {}", crate::truncate(&m.content, 1500)),
                ("assistant", Some(n)) => format!("[{n}'s agent] {}", crate::truncate(&m.content, 1500)),
                ("step", _) if m.content.contains(" put back ") => format!("[Space note] {}. That was on purpose: do not redo it, or offer to, unless someone asks.", crate::truncate(&m.content, 300)),
                ("step", _) => format!("[Space note] {}", crate::truncate(&m.content, 300)),
                _ => crate::truncate(&m.content, 1500),
            };
            json!({"role": if m.role == "user" { "user" } else { "assistant" }, "content": content})
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Suggestions: a Comment person's agent proposes, the host accepts
// ---------------------------------------------------------------------------

fn suggestions_path(root: &Path, id: &str) -> PathBuf {
    dir(root, id).join("suggestions.json")
}

pub fn card_prefix(space: &str) -> String {
    format!("space-{space}-")
}

/// Records a suggestion and puts the accept / not-now card in the chat.
pub fn suggest(root: &Path, s: &Space, by: &str, ask: &str, proposal: &str, people: &[Person]) {
    let path = suggestions_path(root, &s.id);
    let lock = crate::tools::path_lock(&path);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut all: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    let sid = format!("{}", all.as_object().map_or(0, |o| o.len()) + 1);
    all[&sid] = json!({"by": by, "ask": ask, "proposal": proposal, "status": "waiting"});
    let _ = atomic_write_bytes(&path, all.to_string().as_bytes());
    let card = crate::contracts::UiCard::QuickChoiceCard {
        id: format!("{}{sid}", card_prefix(&s.id)),
        prompt: format!("{}'s agent suggests the change above. Make it?", name_of(people, by)),
        choices: vec![
            crate::contracts::UiChoice { id: "accept".into(), label: "Make this change".into(), description: Some("Your agent does it and it is recorded as a change you can put back".into()) },
            crate::contracts::UiChoice { id: "decline".into(), label: "Not now".into(), description: None },
        ],
        selected_id: None,
    };
    store(root, &s.id).lock().unwrap_or_else(|p| p.into_inner()).push_message_with_meta(&s.id, "assistant", "", vec![], vec![card], None);
    audit(root, &s.id, by, "suggested", crate::truncate(ask, 200).as_str());
}

/// Settles a suggestion: Some((task, line for the chat)) when the host accepted and the host's agent should now do it.
pub fn decide(root: &Path, s: &Space, sid: &str, host: &str, accept: bool, people: &[Person]) -> Result<Option<(String, String)>, String> {
    host_only(s, host)?;
    let path = suggestions_path(root, &s.id);
    let lock = crate::tools::path_lock(&path);
    let _g = lock.lock().unwrap_or_else(|p| p.into_inner());
    let mut all: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or("no such suggestion")?;
    let rec = all.get_mut(sid).filter(|r| r["status"] == "waiting").ok_or("that suggestion was already settled")?;
    rec["status"] = json!(if accept { "accepted" } else { "declined" });
    let task = format!("{} asked for this: {}\nTheir agent proposed: {}\nCarry out the proposed change in the shared folder now.", name_of(people, rec["by"].as_str().unwrap_or("")), rec["ask"].as_str().unwrap_or(""), rec["proposal"].as_str().unwrap_or(""));
    let by = rec["by"].as_str().unwrap_or("").to_string();
    let shown = format!("Accepted {}'s suggestion: {}", name_of(people, &by), crate::truncate(rec["ask"].as_str().unwrap_or(""), 200));
    let _ = atomic_write_bytes(&path, all.to_string().as_bytes());
    audit(root, &s.id, host, if accept { "accepted" } else { "declined" }, &format!("suggestion by {}", name_of(people, &by)));
    Ok(accept.then_some((task, shown)))
}

/// Marks a card in the space chat as answered and returns it.
pub fn settle_card(root: &Path, space: &str, card_id: &str, choice: &str) -> Value {
    let st = store(root, space);
    let mut st = st.lock().unwrap_or_else(|p| p.into_inner());
    let found = st.threads.iter().flat_map(|t| t.messages.iter()).flat_map(|m| m.ui_cards.iter()).find(|c| c.id() == card_id).cloned();
    let Some(mut card) = found else { return Value::Null };
    if let crate::contracts::UiCard::QuickChoiceCard { selected_id, .. } = &mut card {
        *selected_id = Some(choice.to_string());
    }
    st.update_ui_card(&card);
    card.to_json()
}

// ---------------------------------------------------------------------------
// The agent's tool
// ---------------------------------------------------------------------------

pub fn tool(ctx: &ToolCtx, args: &Value) -> Result<String, String> {
    let base = Config { data_dir: ctx.root_data_dir.clone(), workspace_dir: ctx.root_data_dir.join("workspace"), memory_path: ctx.root_data_dir.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let people = crate::PeopleState::load(&base).people;
    let thread = args["_thread"].as_str();
    act(&Who { root: &ctx.root_data_dir, me: &ctx.person_id, people: &people, thread }, args).map(|v| v.to_string())
}
