use super::*;
use crate::auth::Role;

/// Company apps: each app's page, who is using it, its tables, and notes to people. The page runs in a locked
/// frame and reaches all of this only through the Ergon window around it, so an app can only ever ask for itself.
pub(super) fn try_route_apps(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
) -> Option<std::io::Result<()>> {
    let rest = req.path.strip_prefix("/api/company/apps/")?;
    let (slug, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let (root, who) = (&state.cfg.data_dir, person.id.as_str());
    let role = crate::auth::resolve_person_role(root, who);
    let parts: Vec<&str> = tail.split('/').collect();
    let have = query_param(&req.query, "have").and_then(|h| h.parse::<u64>().ok());
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    let names = |mut v: Value| {
        // Say who added each row, in words.
        if let Some(rows) = v["rows"].as_array_mut() {
            let people = state.people.read().unwrap_or_else(|e| e.into_inner());
            for r in rows {
                r["_by_name"] = json!(people.people.iter().find(|p| r["_by"] == p.id.as_str()).map_or("", |p| p.name.as_str()));
            }
        }
        v
    };
    let reply = |stream: &mut ConnStream, r: Result<Value, (u16, String)>| match r {
        Ok(v) => respond_json(stream, 200, &v),
        Err((code, msg)) => respond_err(stream, code, &msg),
    };
    Some(match (req.method.as_str(), parts.as_slice()) {
        ("GET", [""]) => {
            let draft = query_param(&req.query, "draft").is_some();
            let meta = crate::appkit::open(root, slug, who, role).and_then(|m| if draft && !role.is_admin() && m["author"] != who { Err((404, "no such app".to_string())) } else { Ok(m) });
            let words = |text: &str| format!("<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><p style=\"font:15px/22px system-ui,sans-serif;padding:16px;color:#555\">{text}</p>");
            match meta {
                Err((code, msg)) => respond_bytes(stream, code, "text/html; charset=utf-8", words(&format!("Ergon can't open this app: {msg}.").replace('&', "&amp;").replace('<', "&lt;")).as_bytes(), &[("Content-Security-Policy", crate::appkit::FRAME_RULES.to_string())]),
                Ok(_) => match crate::appkit::page(root, slug, draft) {
                    Some(html) => respond_bytes(
                        stream,
                        200,
                        "text/html; charset=utf-8",
                        html.as_bytes(),
                        &[("Content-Security-Policy", crate::appkit::FRAME_RULES.to_string()), ("X-Content-Type-Options", "nosniff".to_string()), ("X-Frame-Options", "SAMEORIGIN".to_string()), ("Cache-Control", "no-cache".to_string())],
                    ),
                    None => respond_err(stream, 404, "no such app"),
                },
            }
        }
        ("GET", ["me"]) => reply(stream, crate::appkit::open(root, slug, who, role).map(|_| json!({ "id": person.id, "name": person.name, "role": role.as_str(), "admin": role.is_admin() }))),
        ("GET", ["people"]) => reply(
            stream,
            crate::appkit::open(root, slug, who, role).map(|_| json!({ "people": state.people.read().unwrap_or_else(|e| e.into_inner()).people.iter().map(|p| json!({ "id": p.id, "name": p.name, "role": p.role })).collect::<Vec<_>>() })),
        ),
        ("GET", ["t", table]) => reply(stream, crate::appkit::rows_list(root, slug, table, who, role, have).map(names)),
        ("POST", ["t", table]) => {
            let rows = body["rows"].as_array().cloned().unwrap_or_default();
            reply(stream, crate::appkit::rows_add(root, slug, table, who, role, &rows).map(names))
        }
        ("PATCH", ["t", table, id]) => reply(stream, crate::appkit::rows_set(root, slug, table, who, role, id, &body["set"]).map(|mut v| { v["rows"] = json!([v["row"].take()]); names(v) })),
        ("DELETE", ["t", table, id]) => reply(stream, crate::appkit::rows_remove(root, slug, table, who, role, id)),
        ("POST", ["notify"]) => reply(stream, notify(state, slug, person, role, &body)),
        _ => return None,
    })
}

/// A note from an app: lands on each person's Today as a note and wakes their phone.
fn notify(state: &AppState, slug: &str, from: &Person, role: Role, body: &Value) -> Result<Value, (u16, String)> {
    let meta = crate::appkit::open(&state.cfg.data_dir, slug, &from.id, role)?;
    let text: String = body["text"].as_str().unwrap_or("").chars().filter(|c| !c.is_control() || *c == '\n').take(300).collect::<String>().trim().to_string();
    if text.is_empty() {
        return Err((400, "a note needs some words".into()));
    }
    let to = {
        let people = state.people.read().unwrap_or_else(|e| e.into_inner());
        // Nobody is told about what they just did themselves.
        let mut to = crate::appkit::recipients(&people.people, meta["author"].as_str().unwrap_or(""), body["to"].as_str().unwrap_or(""))?;
        to.retain(|p| p.id != from.id);
        to
    };
    if to.is_empty() {
        return Ok(json!({ "sent": 0 }));
    }
    if !crate::appkit::allow_notes(slug, to.len()) {
        return Err((429, "this app has sent a lot of notes in the last hour: try again later".into()));
    }
    let app = meta["name"].as_str().unwrap_or(slug);
    let mut sent = 0;
    for p in &to {
        let dir = state.cfg.person_config(p).data_dir;
        // The same note is not stacked twice while the first still waits.
        if records::load_decisions(&dir).iter().any(|d| d["status"] == "pending" && d["kind"] == "app_note" && d["app_slug"] == slug && d["summary"] == text.as_str()) {
            continue;
        }
        let id = records::add_decision_with(&dir, "app_note", &text, None, "", json!({ "title": app, "yes": "Got it", "no": "Not now", "app_slug": slug, "from": from.name }));
        proactive_offers::emit_notification(&dir, Some(&state.events), &p.id, "app_note", app, &text, "decision", &id);
        sent += 1;
    }
    Ok(json!({ "sent": sent }))
}
