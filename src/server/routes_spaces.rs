use super::*;
use crate::space_files::RunGuard;
use crate::spaces::{self, Access, Space, Who};

static SPACE_RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Starts this person's agent working in a space. It runs in the background; everyone sees its words and changes as
/// they happen. Looking and proposing only (`suggest`) lets it read but never change anything.
pub(super) fn start_run(state: &Arc<AppState>, runtime: &Arc<PersonRuntime>, person: &Person, s: &Space, message: &str, shown: Option<&str>, suggest: bool) -> Result<String, (u16, String)> {
    let root = state.cfg.data_dir.clone();
    let people = state.people.read().unwrap().people.clone();
    let store = spaces::store(&root, &s.id);
    let history = spaces::history(&root, &store, &s.id, &people);
    store.lock().unwrap_or_else(|p| p.into_inner()).push_by(&s.id, shown.unwrap_or(message), &person.id);
    let mut cfg = effective_cfg(state, runtime);
    if !cfg.model_configured() {
        store.lock().unwrap_or_else(|p| p.into_inner()).push(&s.id, "error", NO_KEY_ERROR);
        return Err((503, NO_KEY_ERROR.to_string()));
    }
    let folder = spaces::folder_of(&root, s);
    // The agent works in the shared folder and nowhere else; its own memory and model stay its own.
    cfg.workspace_dir = folder.clone();
    let run_id = format!("run-{}-{}", records::now_millis(), SPACE_RUN_SEQ.fetch_add(1, Ordering::SeqCst));
    let ctx = ToolCtx { library: state.library.clone(), root_data_dir: root.clone(), person_id: person.id.clone() };
    let (st, space, pid, msg, rid) = (state.clone(), s.clone(), person.id.clone(), message.to_string(), run_id.clone());
    let asker = people.iter().find(|p| p.id == person.id).map_or(person.name.clone(), |p| p.name.clone());
    let _ = std::thread::Builder::new().name("ergon-space-run".to_string()).stack_size(2 * 1024 * 1024).spawn(move || {
        // A space kept on someone's computer starts from what the computer holds now, or says plainly that it cannot.
        let offline = space.device.as_ref().and_then(|_| crate::space_device::need_online(&space).err());
        if space.device.is_some() && offline.is_none() {
            let _ = crate::space_device::pull(&root, &space, false);
        }
        let _guard = RunGuard::enter(&spaces::dir(&root, &space.id), &space.id, &folder, &pid, &space.host, suggest);
        crate::space_files::note_task(&msg);
        let task = if suggest {
            format!("[{asker}] {msg}\n\n(You are only suggesting. Look at what you need but change nothing, and reply with the specific change you would make and why, in a few sentences.)")
        } else if let Some(why) = offline {
            // The computer is the host's: a guest's agent must not call it "your PC".
            let whose = if pid == space.host { String::new() } else { format!(" (that is {}'s computer, not {asker}'s)", people.iter().find(|p| p.id == space.host).map_or("the host", |p| p.name.as_str())) };
            format!("[{asker}] {msg}\n\n[Space status: {why}{whose}. If this needs a change to the files, say that it cannot be saved right now, and stop.]")
        } else {
            format!("[{asker}] {msg}")
        };
        let opts = AgentLoopOptions { preassigned_run_id: Some(rid), asked: Some(msg.clone()), ..AgentLoopOptions::default() };
        let res = run_agent_with_options(&cfg, &ctx, &store, &space.id, &task, &history, Some((&st.live_runs, &st.events, &pid)), opts);
        let chat = || store.lock().unwrap_or_else(|p| p.into_inner());
        match res {
            Ok(out) if suggest => {
                drop(chat());
                spaces::suggest(&root, &space, &pid, &msg, &out.summary, &people);
            }
            Ok(_) => {}
            Err(e) if e == "run cancelled by user" => chat().push(&space.id, "step", "Stopped."),
            Err(e) => chat().push(&space.id, "error", &e),
        }
    });
    Ok(run_id)
}

/// The accept / not-now card of a suggestion (ids look like `space-<space>-<n>`).
pub(super) fn card_action(stream: &mut ConnStream, state: &Arc<AppState>, person: &Person, runtime: &Arc<PersonRuntime>, card_id: &str, body: &Value) -> std::io::Result<()> {
    let Some((space_id, sid)) = card_id.strip_prefix("space-").and_then(|r| r.rsplit_once('-')) else { return respond_err(stream, 404, "ui card not found") };
    let root = &state.cfg.data_dir;
    let Some(s) = spaces::load(root, space_id) else { return respond_err(stream, 404, "ui card not found") };
    let accept = match (body["action"].as_str(), body["choice_id"].as_str()) {
        (Some("choose"), Some("accept")) => true,
        (Some("choose"), Some("decline")) | (Some("dismiss"), _) => false,
        _ => return respond_err(stream, 400, "unsupported card action"),
    };
    let people = state.people.read().unwrap().people.clone();
    let task = match spaces::decide(root, &s, sid, &person.id, accept, &people) {
        Ok(t) => t,
        Err(e) => return respond_err(stream, if e.starts_with("only") { 403 } else { 409 }, &e),
    };
    let card = spaces::settle_card(root, space_id, card_id, if accept { "accept" } else { "decline" });
    if let Some((task, shown)) = task {
        if let Err((code, e)) = start_run(state, runtime, person, &s, &task, Some(&shown), false) {
            return respond_err(stream, code, &e);
        }
    }
    respond_json(stream, 200, &json!({"ok": true, "card": card}))
}

pub(super) fn try_route_spaces(stream: &mut ConnStream, state: &Arc<AppState>, req: &Request, person: &Person, runtime: &Arc<PersonRuntime>) -> Option<std::io::Result<()>> {
    let path = req.path.as_str();
    let rest = path.strip_prefix("/api/spaces")?;
    if !(rest.is_empty() || rest.starts_with('/')) {
        return None;
    }
    let root = &state.cfg.data_dir;
    let people = state.people.read().unwrap().people.clone();
    let w = Who { root, me: &person.id, people: &people, thread: None };
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    let answer = |stream: &mut ConnStream, r: Result<Value, String>| match r {
        Ok(v) => respond_json(stream, 200, &v),
        Err(e) if e.starts_with("there is no such") || e.starts_with("you are not in") => respond_err(stream, 404, &e),
        Err(e) => respond_err(stream, 400, &e),
    };
    Some(match (req.method.as_str(), rest) {
        ("GET", "") => {
            let r = spaces::act(&w, &json!({"action": "list"}));
            answer(stream, r)
        }
        // Names only, so anyone can pick a coworker to share with.
        ("GET", "/people") => {
            // Once accounts exist, only people who can sign in are worth sharing with.
            let accounts: std::collections::HashSet<String> = state.auth.list_users().into_iter().map(|u| u.person_id).collect();
            let signed = state.auth.has_users();
            respond_json(stream, 200, &json!({"people": people.iter().filter(|p| p.id != person.id && (!signed || accounts.contains(&p.id))).map(|p| json!({"id": p.id, "name": p.name})).collect::<Vec<_>>()}))
        }
        // The folders on this person's own computer, for choosing one to share.
        ("GET", "/computer") => {
            let Some((node, name)) = crate::desktop_control::connected_computer_of(root, &person.id) else { return Some(respond_err(stream, 400, "your computer is not connected to Ergon right now: open Ergon on it first")) };
            match crate::remote_tunnel::rpc_call_from_control(&node, "fs.dirs", json!({"path": query_param(&req.query, "path").unwrap_or_default()}), &person.id, "employee", None, 15_000) {
                Ok(mut v) => {
                    v["computer"] = json!(name);
                    respond_json(stream, 200, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/act") => {
            let r = spaces::act(&w, &body);
            answer(stream, r)
        }
        ("GET", id) if !id[1..].contains('/') => {
            let r = spaces::state(&w, &id[1..]);
            answer(stream, r)
        }
        ("GET", p) if p.ends_with("/audit") => {
            let r = spaces::act(&w, &json!({"action": "audit", "space": &p[1..p.len() - 6]}));
            answer(stream, r)
        }
        ("GET", p) if p.ends_with("/file") => {
            let id = &p[1..p.len() - 5];
            let Some(s) = spaces::load(root, id).filter(|s| s.access(&person.id).is_some()) else { return Some(respond_err(stream, 404, "there is no such space")) };
            let (folder, rel) = (spaces::folder_of(root, &s), query_param(&req.query, "path").unwrap_or_default());
            // `before`: the file's words before its newest change, as {"was": text}, or {"was": null} when there is nothing to compare.
            if query_param(&req.query, "before").is_some() {
                return Some(match crate::space_files::before_latest(&spaces::dir(root, id), &folder, &rel) {
                    Ok(was) => respond_json(stream, 200, &json!({"was": was})),
                    Err(e) => respond_err(stream, 404, &e),
                });
            }
            // `change`: what that one change did to the file, {"before": text, "after": text} (null: not kept or not words).
            // With `view` it is the picture itself as that change left it (`side=before`: as it was before the change).
            if let Some(change) = query_param(&req.query, "change") {
                let sdir = spaces::dir(root, id);
                if query_param(&req.query, "view").is_some() {
                    let before = query_param(&req.query, "side").as_deref() == Some("before");
                    return Some(match (crate::space_files::change_bytes(&sdir, &rel, &change, before), picture_type(&rel)) {
                        (Some(bytes), Some(kind)) => respond_picture(stream, kind, &bytes),
                        _ => respond_err(stream, 404, "there is no such picture"),
                    });
                }
                return Some(match crate::space_files::change_texts(&sdir, &rel, &change) {
                    Some((before, after)) => respond_json(stream, 200, &json!({"before": before, "after": after})),
                    None => respond_err(stream, 404, "there is no such change to that file"),
                });
            }
            // `since`: the file's words when the space began keeping it, {"was": text}, or null when nothing ever changed it.
            if query_param(&req.query, "since").is_some() {
                return Some(respond_json(stream, 200, &json!({"was": crate::space_files::text_at_start(&spaces::dir(root, id), &rel)})));
            }
            // `words`: the file as words the screen can draw (a Word file as markdown, a workbook's first sheet as rows).
            if query_param(&req.query, "words").is_some() {
                return Some(match crate::space_files::read_file(&folder, &rel) {
                    Ok(bytes) => match crate::space_files::words_of(&rel, &bytes) {
                        Some(words) => respond_bytes(stream, 200, "text/plain; charset=utf-8", words.as_bytes(), &[("X-Content-Type-Options", "nosniff".to_string())]),
                        None => respond_err(stream, 404, "this file cannot be shown as words"),
                    },
                    Err(e) => respond_err(stream, 404, &e),
                });
            }
            match (crate::space_files::read_file(&folder, &rel), picture_type(&rel).filter(|_| query_param(&req.query, "view").is_some())) {
                (Ok(bytes), Some(kind)) => respond_picture(stream, kind, &bytes),
                (Ok(bytes), None) => respond_bytes(stream, 200, "application/octet-stream", &bytes, &[("Content-Disposition", "attachment".to_string()), ("X-Content-Type-Options", "nosniff".to_string())]),
                (Err(e), _) => respond_err(stream, 404, &e),
            }
        }
        ("POST", p) if p.ends_with("/send") => {
            let id = &p[1..p.len() - 5];
            let Some(s) = spaces::load(root, id) else { return Some(respond_err(stream, 404, "there is no such space")) };
            let Some(level) = s.access(&person.id) else { return Some(respond_err(stream, 404, "there is no such space")) };
            let message = body["message"].as_str().unwrap_or("").trim().to_string();
            if message.is_empty() {
                return Some(respond_err(stream, 400, "message is required"));
            }
            if level < Access::Comment {
                return Some(respond_err(stream, 403, "you can look at this space but not write in it"));
            }
            if body["mode"] == "note" {
                let r = spaces::post(&w, &s, level, &message);
                return Some(answer(stream, r));
            }
            // Comment people's agents only suggest; Drive people can choose to.
            let suggest = level < Access::Drive || body["mode"] == "suggest";
            match start_run(state, runtime, person, &s, &message, None, suggest) {
                Ok(run_id) => respond_json(stream, 202, &json!({"ok": true, "run_id": run_id, "queued": true, "suggesting": suggest})),
                Err((code, e)) => respond_err(stream, code, &e),
            }
        }
        _ => respond_err(stream, 404, "not found"),
    })
}

fn picture_type(rel: &str) -> Option<&'static str> {
    match rel.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
        Some("png") => Some("image/png"),
        Some("jpg" | "jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        Some("svg") => Some("image/svg+xml"),
        _ => None,
    }
}

/// A picture shown in the page. Sandboxed, so even a picture that carries script can do nothing.
fn respond_picture(stream: &mut ConnStream, kind: &str, bytes: &[u8]) -> std::io::Result<()> {
    respond_bytes(stream, 200, kind, bytes, &[("Content-Disposition", "inline".to_string()), ("X-Content-Type-Options", "nosniff".to_string()), ("Content-Security-Policy", "sandbox; default-src 'none'; style-src 'unsafe-inline'".to_string())])
}
