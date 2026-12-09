use super::*;

pub(super) fn is_admin_caller(
    state: &AppState,
    req: &Request,
    person: &Person,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> bool {
    if auth_enforced {
        principal.is_some_and(|p| p.role.is_admin())
    } else {
        let env_manager =
            std::env::var("ERGON_MODE").ok().as_deref() == Some("manager");
        state.gate_token.is_none()
            && host_allowed(req.host.as_deref().unwrap_or(""), &[])
            && (env_manager || desktop_control::is_caller_admin(&state.cfg.data_dir, &person.id))
    }
}

fn parse_json_body(body: &[u8]) -> Result<Value, String> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    serde_json::from_slice(body).map_err(|_| "JSON object body is required".to_string())
}

/// Routes Wave 2 Enterprise Workflows: Economics & Tiered Routing, Fast Triage,
/// Verifiable Goal Loops, Delegation Audit, Team Agents, Decision Precedents,
/// Signal Triggers, Interactive Artifacts & Proposals, Private Evals, Champions & Readiness.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_route_enterprise(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> Option<std::io::Result<()>> {
    let root_cfg = &state.cfg;
    Some(match (req.method.as_str(), req.path.as_str()) {
        // 1. Multi-Model Tiered Router & Economics (/api/economics/*, /api/management/economics, /api/management/routing-policy)
        ("GET", "/api/economics/summary") => {
            let summary = crate::token_economy::economics_summary_json(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
            );
            respond_json(stream, 200, &summary)
        }
        ("GET", "/api/management/economics") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to inspect company economics",
                ));
            }
            let people = state
                .people
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .people
                .clone();
            let mut summary =
                crate::token_economy::management_economics_json(&root_cfg.data_dir, &people);
            let url = state.model_cfg.lock().unwrap_or_else(|p| p.into_inner()).model_base_url.clone();
            summary["provider_confirmed"] = json!(crate::watch::provider_confirmed(&root_cfg.data_dir, &url, crate::watch::now()));
            respond_json(stream, 200, &summary)
        }
        ("POST", "/api/management/routing-policy") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to update routing policy",
                ));
            }
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::model_router::update_routing_policy(&root_cfg.data_dir, &parsed) {
                Ok(policy) => respond_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "policy": policy.to_json(),
                        "routing_policy": policy.to_json(),
                    }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }

        // 2. Fast Calibrated Triage (/api/triage/*)
        ("POST", "/api/triage/classify") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let res = crate::decision_classifier::classify_batch(&parsed);
            respond_json(stream, 200, &res)
        }
        ("POST", "/api/triage/prioritize") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let res = crate::decision_classifier::prioritize_batch(&parsed);
            respond_json(stream, 200, &res)
        }

        // 3. Verifiable Goal Loops (/api/goals*)
        ("GET", "/api/goals") => {
            let goals: Vec<Value> = crate::goal_loops::list_goals(&runtime.cfg.data_dir)
                .into_iter()
                .map(|g| g.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "goals": goals }))
        }
        ("POST", "/api/goals") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::goal_loops::create_goal(&runtime.cfg.data_dir, &parsed) {
                Ok(goal) => respond_json(stream, 201, &json!({ "ok": true, "goal": goal.to_json() })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/goals/") && path.ends_with("/tick") => {
            let id = path
                .strip_prefix("/api/goals/")
                .and_then(|s| s.strip_suffix("/tick"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::goal_loops::tick_goal(&runtime.cfg.data_dir, &id, &parsed) {
                Ok(goal) => respond_json(stream, 200, &json!({ "ok": true, "goal": goal.to_json() })),
                Err(e) if e.contains("not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/goals/") && path.ends_with("/stop") => {
            let id = path
                .strip_prefix("/api/goals/")
                .and_then(|s| s.strip_suffix("/stop"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::goal_loops::stop_goal(
                &runtime.cfg.data_dir,
                &id,
                parsed["reason"].as_str(),
            ) {
                Ok(goal) => respond_json(stream, 200, &json!({ "ok": true, "goal": goal.to_json() })),
                Err(e) if e.contains("not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }

        // 4. Workflow Delegation Audit (/api/delegation/audit*)
        ("GET", "/api/delegation/audit") => {
            let items: Vec<Value> = crate::delegation_audit::list_audits(&runtime.cfg.data_dir)
                .into_iter()
                .map(|a| a.to_json())
                .collect();
            respond_json(
                stream,
                200,
                &json!({ "ok": true, "items": items, "audits": items }),
            )
        }
        ("POST", "/api/delegation/audit") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::delegation_audit::create_audit(&runtime.cfg.data_dir, &parsed) {
                Ok(rec) => {
                    let j = rec.to_json();
                    respond_json(stream, 201, &json!({ "ok": true, "item": j, "audit": j }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path)
            if path.starts_with("/api/delegation/audit/") && path.ends_with("/convert") =>
        {
            let id = path
                .strip_prefix("/api/delegation/audit/")
                .and_then(|s| s.strip_suffix("/convert"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let target = parsed["target"]
                .as_str()
                .or_else(|| {
                    if parsed["cadence"].is_string() {
                        Some("routine")
                    } else {
                        None
                    }
                });
            match crate::delegation_audit::convert_audit(&runtime.cfg.data_dir, &id, target) {
                Ok((rec, conv)) => {
                    let j = rec.to_json();
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "item": j,
                            "audit": j,
                            "converted": conv,
                            "routine": conv.get("routine").cloned().unwrap_or(Value::Null),
                        }),
                    )
                }
                Err(e) if e.contains("not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }

        // 5a. Multiplayer Team Agents (/api/team-agents*)
        ("GET", "/api/team-agents") => {
            let is_admin = is_admin_caller(state, req, person, principal, auth_enforced);
            let agents: Vec<Value> =
                crate::team_agents::list_team_agents(&root_cfg.data_dir, &person.id, is_admin)
                    .into_iter()
                    .map(|a| a.to_json())
                    .collect();
            respond_json(stream, 200, &json!({ "ok": true, "agents": agents }))
        }
        ("POST", "/api/team-agents") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::team_agents::create_team_agent(&root_cfg.data_dir, person, &parsed) {
                Ok(agent) => {
                    respond_json(stream, 201, &json!({ "ok": true, "agent": agent.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path)
            if path.starts_with("/api/team-agents/") && path.ends_with("/policy") =>
        {
            let id = path
                .strip_prefix("/api/team-agents/")
                .and_then(|s| s.strip_suffix("/policy"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let caller_role = principal
                .map(|p| p.role)
                .unwrap_or_else(|| {
                    if is_admin_caller(state, req, person, principal, auth_enforced) {
                        auth::Role::Admin
                    } else {
                        auth::Role::Member
                    }
                });
            let is_peer_agent = req
                .actor_role
                .as_deref()
                .is_some_and(|r| r.trim().eq_ignore_ascii_case("peer_agent"))
                || parsed["peer_agent"].as_bool().unwrap_or(false);
            match crate::team_agents::update_team_agent_policy(
                &root_cfg.data_dir,
                &id,
                &person.id,
                caller_role,
                is_peer_agent,
                &parsed,
            ) {
                Ok(agent) => {
                    respond_json(stream, 200, &json!({ "ok": true, "agent": agent.to_json() }))
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", path) if path.starts_with("/api/team-agents/") && path.ends_with("/join") => {
            let id = path
                .strip_prefix("/api/team-agents/")
                .and_then(|s| s.strip_suffix("/join"))
                .map(percent_decode)
                .unwrap_or_default();
            let is_admin = is_admin_caller(state, req, person, principal, auth_enforced);
            match crate::team_agents::join_team_agent(
                &root_cfg.data_dir,
                &id,
                &person.id,
                is_admin,
            ) {
                Ok(agent) => {
                    respond_json(stream, 200, &json!({ "ok": true, "agent": agent.to_json() }))
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }

        // 5b. Decision Precedents (/api/decisions/precedents*)
        ("GET", "/api/decisions/precedents") => {
            let precedents: Vec<Value> = crate::decision_log::list_precedents(&root_cfg.data_dir)
                .into_iter()
                .map(|p| p.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "precedents": precedents }))
        }
        ("POST", "/api/decisions/precedents") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::decision_log::create_precedent(&root_cfg.data_dir, person, &parsed) {
                Ok(p) => respond_json(
                    stream,
                    201,
                    &json!({ "ok": true, "precedent": p.to_json() }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/decisions/precedents/match") => {
            let q = query_param(&req.query, "q").unwrap_or_default();
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(5);
            let matches: Vec<Value> =
                crate::decision_log::match_precedents(&root_cfg.data_dir, &q, limit)
                    .into_iter()
                    .map(|p| p.to_json())
                    .collect();
            respond_json(stream, 200, &json!({ "ok": true, "matches": matches }))
        }

        // 5c. Declarative Signal Triggers (/api/signals/*)
        ("GET", "/api/signals/rules") => {
            let (rules, events) =
                crate::signal_triggers::list_rules_and_events(&root_cfg.data_dir);
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "rules": rules.into_iter().map(|r| r.to_json()).collect::<Vec<_>>(),
                    "recent_events": events.into_iter().rev().take(20).map(|e| e.to_json()).collect::<Vec<_>>(),
                }),
            )
        }
        ("POST", "/api/signals/rules") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::signal_triggers::create_rule(&root_cfg.data_dir, &person.id, &parsed) {
                Ok(r) => respond_json(stream, 201, &json!({ "ok": true, "rule": r.to_json() })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/signals/emit") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let ev_type = parsed["event_type"]
                .as_str()
                .or_else(|| parsed["event_kind"].as_str())
                .unwrap_or("");
            match crate::signal_triggers::emit_signal_with_dedup(&root_cfg.data_dir, ev_type, &parsed) {
                Ok((mut ev, matched, deduplicated)) => {
                    if !deduplicated && !matched.is_empty() {
                        let live_cfg = live_root_cfg(state);
                        ev.dispatches = crate::signal_triggers::dispatch_matched_rules(
                            &live_cfg,
                            &state.library,
                            &ev,
                            &matched,
                            &parsed,
                            true,
                        );
                    }
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "deduplicated": deduplicated,
                            "event": ev.to_json(),
                            "matched_rules": matched.into_iter().map(|r| r.to_json()).collect::<Vec<_>>(),
                        }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }

        // 6. Interactive Artifacts, Annotations & Shared Proposals
        ("POST", "/api/artifacts/publish-interactive") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::interactive_briefs::publish_interactive_artifact(
                &runtime.cfg.data_dir,
                &person.id,
                &parsed,
            ) {
                Ok(val) => respond_json(stream, 201, &val),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", path)
            if path.starts_with("/api/artifacts/live/") && path.ends_with(".md") =>
        {
            let id = path
                .strip_prefix("/api/artifacts/live/")
                .and_then(|s| s.strip_suffix(".md"))
                .map(percent_decode)
                .unwrap_or_default();
            match crate::interactive_briefs::load_live_artifact(&runtime.cfg.data_dir, &id, true) {
                Ok(md) => respond_bytes(
                    stream,
                    200,
                    "text/markdown; charset=utf-8",
                    md.as_bytes(),
                    &[("X-Content-Type-Options", "nosniff".to_string())],
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", path) if path.starts_with("/api/artifacts/live/") => {
            let id = path
                .strip_prefix("/api/artifacts/live/")
                .map(percent_decode)
                .unwrap_or_default();
            match crate::interactive_briefs::load_live_artifact(&runtime.cfg.data_dir, &id, false)
            {
                Ok(html) => respond_bytes(
                    stream,
                    200,
                    "text/html; charset=utf-8",
                    html.as_bytes(),
                    &[
                        (
                            "Content-Security-Policy",
                            crate::interactive_briefs::LIVE_ARTIFACT_CSP.to_string(),
                        ),
                        ("X-Content-Type-Options", "nosniff".to_string()),
                        // Ergon shows these pages inside itself, so its own pages may frame them.
                        ("X-Frame-Options", "SAMEORIGIN".to_string()),
                    ],
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/deliverables/annotate") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::interactive_briefs::annotate_deliverable(
                &runtime.cfg.data_dir,
                &person.name,
                &parsed,
            ) {
                Ok(val) => respond_json(stream, 201, &val),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/proposals/shared") => {
            let proposals = crate::interactive_briefs::list_shared_proposals(&root_cfg.data_dir);
            respond_json(stream, 200, &json!({ "ok": true, "proposals": proposals }))
        }
        ("POST", "/api/proposals/shared") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::interactive_briefs::submit_shared_proposal(
                &root_cfg.data_dir,
                person,
                &parsed,
            ) {
                Ok(val) => respond_json(stream, 201, &val),
                Err(e) => respond_err(stream, 400, &e),
            }
        }

        // 7. Private Evals, Champions, 6-Dimension Readiness & Quality Evaluation
        ("GET", "/api/management/evals") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view private evals",
                ));
            }
            let evals: Vec<Value> = crate::private_evals::list_evals(&root_cfg.data_dir)
                .into_iter()
                .map(|e| e.to_public_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "evals": evals }))
        }
        ("POST", "/api/management/evals") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to create private evals",
                ));
            }
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::private_evals::create_eval(&root_cfg.data_dir, &parsed) {
                Ok(suite) => respond_json(
                    stream,
                    201,
                    &json!({ "ok": true, "eval": suite.to_public_json() }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/evals/") && path.ends_with("/run") =>
        {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to run private evals",
                ));
            }
            let id = path
                .strip_prefix("/api/management/evals/")
                .and_then(|s| s.strip_suffix("/run"))
                .map(percent_decode)
                .unwrap_or_default();
            match crate::private_evals::run_eval(&root_cfg.data_dir, &id) {
                Ok(suite) => respond_json(
                    stream,
                    200,
                    &json!({ "ok": true, "eval": suite.to_public_json() }),
                ),
                Err(e) if e.contains("not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/evals/") && path.ends_with("/reveal") =>
        {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to reveal private evals",
                ));
            }
            let id = path
                .strip_prefix("/api/management/evals/")
                .and_then(|s| s.strip_suffix("/reveal"))
                .map(percent_decode)
                .unwrap_or_default();
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::private_evals::reveal_eval(
                &root_cfg.data_dir,
                &id,
                parsed["winner_label"].as_str(),
            ) {
                Ok(suite) => respond_json(
                    stream,
                    200,
                    &json!({ "ok": true, "eval": suite.to_public_json() }),
                ),
                Err(e) if e.contains("not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/management/readiness" | "/api/enterprise/readiness") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view readiness scorecard",
                ));
            }
            let people = state
                .people
                .read()
                .unwrap_or_else(|p| p.into_inner())
                .people
                .clone();
            let card = crate::readiness::compute_readiness_scorecard(&root_cfg.data_dir, &people);
            respond_json(stream, 200, &card)
        }
        ("GET", "/api/management/champions") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to list team champions",
                ));
            }
            let champions: Vec<Value> = crate::readiness::list_champions(&root_cfg.data_dir)
                .into_iter()
                .map(|c| c.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "champions": champions }))
        }
        ("POST", "/api/management/champions") => {
            if !is_admin_caller(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to save team champions",
                ));
            }
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match crate::readiness::upsert_champion(&root_cfg.data_dir, &parsed) {
                Ok(champ) => respond_json(
                    stream,
                    201,
                    &json!({ "ok": true, "champion": champ.to_json() }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/quality-bars/evaluate") => {
            let parsed = match parse_json_body(&req.body) {
                Ok(v) => v,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            let text = parsed["text"].as_str().unwrap_or("");
            let artifact_class = parsed["artifact_class"].as_str().unwrap_or("general");
            let is_shared = parsed["is_shared_channel"].as_bool().unwrap_or(false);
            let res = crate::quality_bar::evaluate_artifact_class(text, artifact_class, is_shared);
            respond_json(stream, 200, &json!({ "ok": true, "evaluation": res.to_json() }))
        }

        _ => return None,
    })
}
