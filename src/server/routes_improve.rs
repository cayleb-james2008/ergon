use super::routes_enterprise::is_admin_caller;
use super::*;
use crate::improve;

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

/// The proposal queue and the weekly "Ergon got better" report (see docs/SELF-IMPROVEMENT.md).
/// Anyone may file a proposal or a signal; reading the queue and deciding is for administrators.
pub(super) fn try_route_improve(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> Option<std::io::Result<()>> {
    let root = &state.cfg;
    let path = req.path.strip_prefix("/api/improve")?;
    let admin = is_admin_caller(state, req, person, principal, auth_enforced);
    let body: Value = if req.method == "POST" { serde_json::from_slice(&req.body).unwrap_or(Value::Null) } else { Value::Null };
    let done = |stream: &mut ConnStream, r: Result<Value, String>| match r {
        Ok(v) => respond_json(stream, 200, &v),
        Err(e) => respond_err(stream, 400, &e),
    };
    if req.method == "POST" && matches!(path, "/signal" | "/proposals") {
        // Open to everyone: a person's own signals and what agents notice.
        return Some(if path == "/signal" {
            let r = improve::record_signal(root, text(&body, "kind"), text(&body, "target"), &person.id, None, None, body["minutes"].as_f64(), text(&body, "note"));
            done(stream, r.map(|_| json!({"ok": true})))
        } else {
            let evidence: Vec<String> = body["evidence"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(str::to_string)).collect();
            let made = improve::propose(root, &format!("agent:{}", person.id), text(&body, "kind"), text(&body, "target"), text(&body, "title"), text(&body, "why"), text(&body, "after"), &evidence);
            let made = made.inspect(|p| {
                if let Some(b) = crate::duties::built_in(root, text(&body, "target")) {
                    improve::set_baseline(root, p["id"].as_str().unwrap_or(""), &b);
                }
            });
            done(stream, made.map(|p| test_and_offer(state, runtime, person, &p)))
        });
    }
    if !admin {
        return Some(respond_err(stream, 403, "forbidden: administrator role required"));
    }
    let now = records::now_millis();
    let who = person.id.as_str();
    Some(match (req.method.as_str(), path) {
        ("GET", "") => respond_json(stream, 200, &improve::overview(root, now)),
        ("GET", "/report") => respond_json(stream, 200, &improve::weekly_report(root, now)),
        ("POST", "/cases") => {
            let r = improve::add_case(root, text(&body, "target"), text(&body, "id"), text(&body, "input"), body["checks"].clone(), text(&body, "split"), body["gold"].as_str());
            done(stream, r.map(|_| json!({"ok": true})))
        }
        ("POST", "/auto") => {
            improve::set_auto_propose(root, body["on"].as_bool().unwrap_or(false), who);
            respond_json(stream, 200, &json!({"auto_propose": improve::auto_propose_on(root)}))
        }
        ("POST", "/auto-approve") => {
            let r = improve::set_auto_approve(root, text(&body, "scope"), body["on"].as_bool().unwrap_or(false), who);
            done(stream, r.map(|_| json!({"scope": text(&body, "scope"), "on": improve::auto_approve_on(root, text(&body, "scope"))})))
        }
        ("POST", "/pause") => {
            improve::set_paused(root, body["on"].as_bool().unwrap_or(true), who);
            respond_json(stream, 200, &json!({"paused": improve::paused(root)}))
        }
        ("POST", p) => {
            let Some((id, action)) = p.trim_start_matches('/').rsplit_once('/') else { return Some(respond_err(stream, 404, "not found")) };
            let r = match action {
                "approve" => improve::approve(root, id, who).inspect(|_| improve::open_ticket(root, &runtime.cfg.data_dir, person, id)),
                "deny" => improve::deny(root, id, who),
                "undo" => improve::undo(root, id, who, text(&body, "reason")),
                "advance" => improve::advance(root, id),
                _ => return Some(respond_err(stream, 404, "not found")),
            };
            done(stream, r)
        }
        _ => respond_err(stream, 404, "not found"),
    })
}

/// A new proposal is tested straight away; one that passes goes to the administrators' Today lists.
fn test_and_offer(state: &AppState, runtime: &Arc<PersonRuntime>, person: &Person, p: &Value) -> Value {
    let id = text(p, "id");
    let run = crate::duties::model_runner(&runtime.cfg);
    let tested = improve::test(&state.cfg, id, &run).unwrap_or_else(|e| json!({"id": id, "status": "proposed", "note": e}));
    let tested = if text(&tested, "status") == "ready" { improve::auto_decide(&state.cfg, id).unwrap_or(tested) } else { tested };
    if text(&tested, "status") == "accepted" {
        improve::open_ticket(&state.cfg, &runtime.cfg.data_dir, person, id);
    }
    if text(&tested, "status") == "ready" {
        let admins: Vec<PathBuf> = state
            .auth
            .list_users()
            .into_iter()
            .filter(|u| u.role.is_admin() && !u.disabled)
            .filter_map(|u| state.people.read().unwrap_or_else(|p| p.into_inner()).people.iter().find(|p| p.id == u.person_id).map(|p| state.cfg.person_config(p).data_dir))
            .collect();
        improve::post_cards(&state.cfg, id, &admins);
    }
    tested
}
