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
        ("GET", "") => {
            let mut o = improve::overview(root, now);
            o["report"] = improve::with_ai_check(o["report"].take(), &state.updater.snapshot()["ai_check"]);
            respond_json(stream, 200, &o)
        }
        ("GET", "/library") => respond_json(stream, 200, &library_view(state)),
        ("POST", "/library/run") => respond_json(stream, 200, &json!({"changes": library_cycle(state, now, true)})),
        ("POST", "/library/restore") => {
            let r = crate::upkeep::restore(&root.data_dir, &mut state.library.lock().unwrap(), text(&body, "id"));
            done(stream, r.map(|_| library_view(state)))
        }
        ("GET", "/report") => respond_json(stream, 200, &improve::with_ai_check(improve::weekly_report(root, now), &state.updater.snapshot()["ai_check"])),
        ("GET", "/mistakes") => respond_json(stream, 200, &json!({"cases": improve::mistakes::cases(root)})),
        // The one place a reply is judged against a case's checks, so the nightly script never has its own copy of the rules.
        ("POST", "/check") => {
            let out = text(&body, "output");
            respond_json(stream, 200, &json!({"passed": body["checks"].as_array().into_iter().flatten().map(|c| improve::check(c, out)).collect::<Vec<_>>()}))
        }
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
    let tested = improve::settle_by_rule(&state.cfg, &runtime.cfg.data_dir, person, tested);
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

/// What the library did on its own, and what an administrator can put back.
fn library_view(state: &AppState) -> Value {
    let st = crate::upkeep::state(&state.cfg.data_dir);
    let lib = state.library.lock().unwrap();
    let resting: Vec<Value> = lib.items.iter().filter(|i| i.retired).map(|i| json!({"id": i.id, "name": i.name})).collect();
    let shared: Vec<Value> = lib.items.iter().filter(|i| st["shared"][&i.id].is_object()).map(|i| json!({"id": i.id, "name": i.name})).collect();
    json!({"changes": st["changes"].as_array().cloned().unwrap_or_default(), "resting": resting, "shared": shared})
}

/// The shared library's own housekeeping: hourly (or when an administrator asks), never while
/// improvements are paused. The parts that use the model also need automatic proposals switched on.
pub(super) fn library_cycle(st: &AppState, now: u64, asked: bool) -> Vec<Value> {
    static LAST: std::sync::Mutex<Option<(std::path::PathBuf, u64)>> = std::sync::Mutex::new(None);
    if crate::improve::paused(&st.cfg) {
        return Vec::new();
    }
    {
        let mut last = LAST.lock().unwrap();
        if !asked && last.as_ref().is_some_and(|(d, t)| *d == st.cfg.data_dir && now < t + 3_600_000) {
            return Vec::new();
        }
        *last = Some((st.cfg.data_dir.clone(), now));
    }
    let people = st.people.read().unwrap().people.clone();
    let dirs: Vec<(Person, std::path::PathBuf)> = people.iter().map(|p| (p.clone(), runtime_for(st, p).cfg.data_dir.clone())).collect();
    let mut covered_tasks = std::collections::HashMap::new();
    // A failing tool gets its rewrite before anything decides to set it aside.
    if crate::improve::auto_propose_on(&st.cfg) {
        let root = effective_cfg(st, &runtime_for(st, &Person { id: "default".into(), name: String::new(), role: String::new() }));
        if root.model_configured() {
            crate::upkeep::fix_failing(&root, &st.library);
            crate::upkeep::improve_the_fixer(&root, &st.library);
            if let Err(e) = super::routes_company::growth_scout(st, now, false) {
                crate::logging::info("ergon::growth_ideas", &format!("no look this time: {e}"));
            }
            let people_cfgs: Vec<(Person, Config)> = people
                .iter()
                .map(|p| (p.clone(), effective_cfg(st, &runtime_for(st, p))))
                .collect();
            let lib_snap = st.library.lock().unwrap().clone();
            let company_analysis = crate::proactive_offers::analyze_company_offers(
                &root,
                &people_cfgs,
                &lib_snap,
                Some(&st.events),
            );
            for plan in company_analysis.shared_plans {
                crate::proactive_offers::build_shared_in_background(
                    plan,
                    st.library.clone(),
                    st.events.clone(),
                );
            }
            covered_tasks = company_analysis.covered_tasks_by_person;
            let empty_tasks: Vec<String> = Vec::new();
            for (p, dir) in &dirs {
                let excluded = covered_tasks.get(&p.id).unwrap_or(&empty_tasks);
                if crate::upkeep::due_for_a_look_excluding(&st.cfg.data_dir, &p.id, dir, now, excluded) {
                    super::routes_company::analyze_and_stage_excluding(st, &runtime_for(st, p), &p.id, excluded);
                }
            }
        }
    }
    crate::upkeep::run_excluding(&st.cfg.data_dir, &dirs, &mut st.library.lock().unwrap(), now, crate::upkeep::UNUSED_DAYS, &covered_tasks)
}
