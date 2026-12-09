use super::*;

/// Routes decisions, proactive offers, morning brief, company DB/memory, tools, notifications, keys, webhooks, self-improvement, and quality bars.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_route_company_work(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> Option<std::io::Result<()>> {
    let root_cfg = &state.cfg;
    let _ = root_cfg;
    Some(match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/decisions") => {
            let decisions = records::load_decisions(&runtime.cfg.data_dir);
            respond_json(stream, 200, &json!({"decisions": decisions}))
        }
        ("GET", "/api/offers") => {
            // Refresh first, so the inbox shows what the work log has
            // newly earned since the last look. The library is cloned
            // and the lock dropped before the scan does file I/O —
            // the mutex guards the in-memory items, nothing slower.
            let lib = state.library.lock().unwrap().clone();
            let suite = library::load_suite(&runtime.cfg.data_dir);
            let offers = refresh_offers_and_notify(
                &runtime.cfg,
                &suite,
                &lib,
                Some(&state.events),
                &person.id,
            );
            respond_json(stream, 200, &json!({"offers": offers}))
        }
        ("GET", "/api/brief") => {
            let lib = state.library.lock().unwrap().clone();
            let suite = library::load_suite(&runtime.cfg.data_dir);
            refresh_offers_and_notify(
                &runtime.cfg,
                &suite,
                &lib,
                Some(&state.events),
                &person.id,
            );
            let brief = records::build_brief(&runtime.cfg, &person.name, &suite, &lib);
            respond_json(stream, 200, &brief)
        }
        // Messages that go without asking: the list, the one-tap off, and the administrator's switch.
        ("GET", "/api/trust") => {
            let mut v = crate::trust::status(&runtime.cfg.data_dir);
            v["can_switch"] = json!(!auth_enforced || principal.is_some_and(|p| p.role.is_admin()));
            respond_json(stream, 200, &v)
        }
        ("POST", "/api/trust/revoke") => {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            crate::trust::forget(&runtime.cfg.data_dir, body["key"].as_str().unwrap_or(""));
            respond_json(stream, 200, &json!({"ok": true}))
        }
        ("POST", "/api/trust/switch") => {
            if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                return Some(respond_err(stream, 403, "forbidden: admin role required"));
            }
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(on) = body["enabled"].as_bool() else {
                return Some(respond_err(stream, 400, "enabled must be true or false"));
            };
            match crate::trust::set_enabled(&root_cfg.data_dir, on) {
                Ok(()) => respond_json(stream, 200, &json!({"ok": true})),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("GET", "/api/today") => {
            let mut today = records::build_today(&runtime.cfg);
            // Tripwire events from today join the stream — warnings and
            // up only (individual decoy probes stay in Settings → Security),
            // and never twice: an event already shown as a decision title
            // is not repeated.
            let date = today["date"].as_str().unwrap_or("").to_string();
            let mut decision_titles: Vec<String> = records::load_decisions(&runtime.cfg.data_dir)
                .iter()
                .filter_map(|d| d["summary"].as_str().map(|s| s.to_string()))
                .collect();
            if person.id != "default" {
                // Machine-level notices live in the default desk's inbox.
                decision_titles.extend(
                    records::load_decisions(&root_cfg.data_dir)
                        .iter()
                        .filter_map(|d| d["summary"].as_str().map(|s| s.to_string())),
                );
            }
            if let Some(events) = today["events"].as_array_mut() {
                // Colleagues' set-aside memory notes show here for whoever
                // looks after this Ergon: they are a line, never a question.
                let set_aside = tripwire::set_aside_for_admin(&root_cfg.data_dir, &person.id, 20);
                let own = tripwire::events_for(&root_cfg.data_dir, &person.id, 200);
                for (e, always) in own.into_iter().map(|e| (e, false)).chain(set_aside.into_iter().map(|e| (e, true))) {
                    let ts = e["ts"].as_u64().unwrap_or(0);
                    let sev = tripwire::Severity::from_label(e["severity"].as_str().unwrap_or(""));
                    let title = e["title"].as_str().unwrap_or("");
                    if (always || sev >= tripwire::Severity::Warning)
                        && records::date_string_local(ts) == date
                        && !decision_titles.iter().any(|t| t == title)
                    {
                        events.push(json!({
                            "ts": ts,
                            "kind": "security",
                            "title": e["title"],
                            "detail": e["detail"],
                            "severity": e["severity"],
                            "action": e["action"],
                        }));
                    }
                }
                events.sort_by_key(|e| std::cmp::Reverse(e["ts"].as_u64().unwrap_or(0)));
            }
            respond_json(stream, 200, &today)
        }
        ("GET", "/api/graph") => {
            // Cloned snapshots, locks dropped: build_graph reads
            // workspace files from disk and must not hold the
            // people/library locks across that I/O.
            // In auth-enforced mode, non-admins see ONLY their own
            // isolated node/work/files — never other employees' data.
            let people_snapshot = if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                vec![person.clone()]
            } else {
                state.people.read().unwrap().people.clone()
            };
            let lib = state.library.lock().unwrap().clone();
            respond_json(
                stream,
                200,
                &records::build_graph(&people_snapshot, root_cfg, &lib),
            )
        }
        ("POST", path) if path.starts_with("/api/decisions/") => {
            let rest = path.trim_start_matches("/api/decisions/");
            let (id, action) = match rest.rsplit_once('/') {
                Some((i, a)) => (i.to_string(), a.to_string()),
                None => {
                    return Some(respond_err(stream, 404, "not found"))}
            };
            // Estimates wait in the estimator's own list; an administrator or project manager settles them from the Office desk.
            let estimator_rt;
            let runtime = {
                let own = records::load_decisions(&runtime.cfg.data_dir).iter().any(|d| d["id"].as_str() == Some(id.as_str()));
                let estimator = crate::desk::estimator_id(root_cfg);
                let who = state.people.read().unwrap().people.iter().find(|p| p.id == estimator).cloned();
                match who {
                    Some(who) if !own && principal.is_some_and(|p| p.role.is_admin() || p.role == auth::Role::Pm) => {
                        estimator_rt = runtime_for(state, &who);
                        &estimator_rt
                    }
                    _ => runtime,
                }
            };
            if action == "edit" {
                let body = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v["body"].as_str().map(str::to_string)).unwrap_or_default();
                if body.trim().is_empty() || crate::improve::has_placeholder(&body) {
                    return Some(respond_err(stream, 400, "Please fill in every blank, such as [Your Name], before saving."));
                }
                return Some(match records::edit_pending_draft(&runtime.cfg.data_dir, &id, &body) {
                    Ok(old) => {
                        crate::improve::note_edit(root_cfg, &id, &old, &body);
                        crate::desk_learning::learn_later(&effective_cfg(state, runtime), crate::desk_learning::Moment::edit(&old, &body));
                        respond_json(stream, 200, &json!({"ok": true}))
                    }
                    Err(e) => respond_err(stream, 400, &e),
                });
            }
            // "Not now" on a question is not a no: it comes back later, the work stays paused.
            if action == "later" {
                let hours: u64 = 4;
                return Some(if records::snooze_decision(&runtime.cfg.data_dir, &id, records::now_millis() + hours * 3_600_000) {
                    respond_json(stream, 200, &json!({"ok": true, "snoozed_hours": hours}))
                } else {
                    respond_err(stream, 409, "that question is not waiting any more")
                });
            }
            if action != "approve" && action != "deny" {
                return Some(respond_err(stream, 404, "not found"));
            }
            // A question with named choices needs one of them: the answer goes on to the paused work, and asking again keeps it waiting.
            let picked = serde_json::from_slice::<Value>(&req.body).ok().and_then(|v| v["choice"].as_str().map(str::to_string));
            if action == "approve" {
                let pending = records::load_decisions(&runtime.cfg.data_dir).into_iter().find(|d| d["id"].as_str() == Some(id.as_str()));
                if let Some(d) = pending.filter(|d| d["kind"] == "checkpoint" && d["input_mode"] == "choice") {
                    let options: Vec<&str> = d["choices"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    if !options.is_empty() && !picked.as_deref().is_some_and(|c| options.contains(&c)) {
                        return Some(respond_err(stream, 400, &format!("Pick one of: {}", options.join(", "))));
                    }
                }
            }
            match records::resolve_decision(&runtime.cfg, &id, action == "approve") {
                Ok((decision, outcome)) => {
                    // Tripwire decisions act after the settle (blocking a
                    // site, quarantining a file, publishing a held skill
                    // need app state the records lock must not span).
                    let (decision, outcome) = settle_tripwire_decision(state, runtime, person, &decision, action == "approve")
                        .unwrap_or((decision, outcome));
                    let (decision, outcome) = settle_it_change(state, runtime, person, &decision, action == "approve")
                        .unwrap_or((decision, outcome));
                    let (decision, outcome) = settle_org_escalation_decision(state, runtime, person, &decision, action == "approve")
                        .unwrap_or((decision, outcome));
                    let (decision, outcome) = crate::harness_steward::settle_overlay_decision(&runtime.cfg.data_dir, &decision, action == "approve")
                        .unwrap_or((decision, outcome));
                    let (decision, outcome) = if decision["kind"].as_str() == Some("mcp_tool_call") {
                        let final_outcome = if action == "approve" {
                            mcp::settle_mcp_decision(&runtime.cfg, &decision)
                        } else {
                            "You said no - MCP tool call was cancelled.".to_string()
                        };
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("chain_offer") {
                        let final_outcome = crate::proactive_offers::settle_chain_offer_decision(
                            &root_cfg.data_dir,
                            &person.id,
                            &decision,
                            action == "approve",
                        );
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("tool_offer") {
                        let final_outcome = {
                            let mut lib = state.library.lock().unwrap();
                            tool_builder::settle_tool_offer_decision(
                                &root_cfg.data_dir,
                                &runtime.cfg.data_dir,
                                &mut lib,
                                &decision,
                                action == "approve",
                            )
                        };
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("estimate_signoff") {
                        let final_outcome = crate::desk::estimating::settle_signoff(
                            root_cfg,
                            &runtime.cfg,
                            &decision,
                            action == "approve",
                        );
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("plugin_action") {
                        let final_outcome = crate::plugins::settle_plugin_action_decision(
                            &runtime.cfg,
                            &decision,
                            action == "approve",
                        );
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("pc_work") {
                        let final_outcome = crate::desktop_control::settle_pc_work(
                            &root_cfg.data_dir,
                            &person.id,
                            &decision,
                            action == "approve",
                        );
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else if decision["kind"].as_str() == Some("cli_adapter") {
                        let final_outcome = crate::cli_anything::settle_cli_adapter_decision(
                            &runtime.cfg,
                            &decision,
                            action == "approve",
                        );
                        let updated = records::set_decision_outcome(
                            &runtime.cfg.data_dir,
                            &id,
                            &final_outcome,
                        )
                        .unwrap_or(decision);
                        (updated, final_outcome)
                    } else {
                        (decision, outcome)
                    };
                    // A named answer reads as that answer: "No, don't send it" is never shown as a plain "Approved".
                    let outcome = match picked.as_deref() {
                        Some(c) if action == "approve" && decision["kind"] == "checkpoint" => {
                            let said = format!("You chose \u{201c}{c}\u{201d}.");
                            let _ = records::set_decision_outcome(&runtime.cfg.data_dir, &id, &said);
                            said
                        }
                        _ => outcome,
                    };
                    if decision["kind"].as_str() == Some("checkpoint") {
                        if let Some(prun_id) = decision["pipeline_run_id"].as_str().filter(|s| !s.is_empty()) {
                            let env = pipeline_exec_env(
                                state,
                                person,
                                runtime,
                                &ToolCtx {
                                    library: state.library.clone(),
                                    root_data_dir: root_cfg.data_dir.clone(),
                                    person_id: person.id.clone(),
                                },
                            );
                            let mut resume_body = json!({
                                "action": if action == "approve" { "approve" } else { "reject" }
                            });
                            if let Some(c) = picked.as_deref() {
                                resume_body["choice"] = json!(c);
                            }
                            if let Err(e) = pipelines::resume_pipeline(env, prun_id, &resume_body, true) {
                                crate::logging::warn("ergon::decisions", &format!("the paused work did not continue after your answer: {e:?}"));
                            }
                        }
                    } else if decision["kind"].as_str() == Some("connector_delivery") {
                        if let Some(linked_run) = pipelines::find_run_by_checkpoint_id(&runtime.cfg.data_dir, &id)
                            .or_else(|| pipelines::find_company_run_by_checkpoint_id(&root_cfg.data_dir, &id))
                        {
                            let env = pipeline_exec_env(
                                state,
                                person,
                                runtime,
                                &ToolCtx {
                                    library: state.library.clone(),
                                    root_data_dir: root_cfg.data_dir.clone(),
                                    person_id: person.id.clone(),
                                },
                            );
                            let resume_body = json!({
                                "action": if action == "approve" { "approve" } else { "reject" }
                            });
                            let _ = pipelines::resume_pipeline(env, &linked_run.run_id, &resume_body, true);
                        }
                    }
                    // The same card may be open in chat, here or on another computer: it stops asking.
                    if let Some(mut stored) = ui_cards::get_card(&runtime.cfg.data_dir, &format!("perm-{id}")) {
                        if let crate::contracts::UiCard::PermissionGateCard { status, .. } = &mut stored.card {
                            *status = card_end(if action == "approve" { "approved" } else { "denied" }, &outcome).to_string();
                            let _ = ui_cards::upsert_card(&runtime.cfg.data_dir, &stored.thread_id, "", &stored.card);
                            state.events.publish("ui_card_resolve", &person.id, "", &stored.thread_id, json!({"card": stored.card.to_json()}));
                        }
                    }
                    // The outcome reports back into the thread the
                    // decision came from, so the record is complete
                    // where the work happened.
                    let tid = decision["thread_id"].as_str().unwrap_or("");
                    if !tid.is_empty() {
                        let mut store = runtime.store.lock().unwrap();
                        store.push(tid, "step", &settled_line(&decision, &outcome));
                        if let Some(note) = crate::desktop_control::app_step_note(&decision, action == "approve", &outcome) {
                            store.push(tid, "assistant", &note);
                        }
                        // The parked-delete note says the file is still
                        // there; once settled it must say what happened (ER1).
                        if let Some(path) = decision["path"].as_str().filter(|_| decision["kind"] == "delete") {
                            let settled = if action != "approve" {
                                format!("Note: {path} was kept because you declined the deletion.")
                            } else if outcome.starts_with("Approved and done") {
                                format!("Note: {path} was deleted after you approved it.")
                            } else if outcome.starts_with("Approved: ") {
                                format!("Note: {path} was already gone when you approved it.")
                            } else {
                                format!("Note: {path} was not deleted; see the decision settled above.")
                            };
                            store.settle_note(tid, &parked_note(path), &settled);
                        }
                    }
                    state.search_cache.invalidate(&person.id);
                    let dec_owner = records::infer_person_id(&runtime.cfg.data_dir);
                    crate::agent_handoff::on_decision_settled(root_cfg, &dec_owner, &decision, action == "approve", &outcome);
                    super::routes_runs::continue_with_new_tool(state, person, runtime, &decision, &outcome);
                    let approved = action == "approve";
                    let dec_artifact_id = decision["artifact_id"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            if decision["kind"].as_str() == Some("tool_offer") {
                                decision["tool_name"]
                                    .as_str()
                                    .map(crate::slugify)
                                    .filter(|s| !s.is_empty())
                            } else {
                                None
                            }
                        });
                    if let Some(ref art_id) = dec_artifact_id {
                        let art_kind = decision["artifact_kind"]
                            .as_str()
                            .unwrap_or("tool")
                            .to_string();
                        let sum = {
                            let mut lib = state.library.lock().unwrap();
                            let art_ver = lib.get(art_id).map(|i| i.version).unwrap_or(1);
                            self_improve::record_outcome(
                                &root_cfg.data_dir,
                                Some(&mut lib),
                                self_improve::OutcomeRecord {
                                    id: String::new(),
                                    ts_ms: records::now_millis(),
                                    person_id: person.id.clone(),
                                    artifact_kind: art_kind,
                                    artifact_id: art_id.clone(),
                                    artifact_version: art_ver,
                                    run_id: tid.to_string(),
                                    task: decision["summary"].as_str().unwrap_or("").to_string(),
                                    approved: Some(approved),
                                    edits_needed: 0,
                                    reruns: 0,
                                    time_saved_mins: 0.0,
                                    explicit_score: None,
                                    quality_score: 0.0,
                                    feedback: Some(outcome.clone()),
                                },
                            )
                        };
                        if let Some(prev_v) = sum.rolled_back_to {
                            connectors::dispatch_event_webhooks(
                                &root_cfg.data_dir,
                                "evolution.rolled_back",
                                json!({
                                    "artifact_id": sum.record.artifact_id,
                                    "kind": sum.record.artifact_kind,
                                    "rolled_back_to": prev_v,
                                    "reason": sum.rollback_reason,
                                    "person_id": person.id,
                                }),
                            );
                        }
                    }
                    connectors::dispatch_event_webhooks(
                        &root_cfg.data_dir,
                        "decision.settled",
                        json!({
                            "decision_id": decision["id"],
                            "kind": decision["kind"],
                            "status": decision["status"],
                            "approved": approved,
                            "outcome": outcome,
                            "person_id": person.id,
                            "thread_id": tid,
                        }),
                    );
                    if approved {
                        let _ = crate::signal_triggers::emit_for_approval(
                            &live_root_cfg(state),
                            &state.library,
                            &person.id,
                            &decision,
                            true,
                        );
                    }
                    respond_json(
                        stream,
                        200,
                        &json!({"decision": decision, "outcome": outcome}),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/offers/analyze") => respond_json(stream, 200, &analyze_and_stage(state, runtime, &person.id)),
        ("POST", path) if path.starts_with("/api/offers/") => {
            let rest = path.trim_start_matches("/api/offers/");
            let (id, action) = match rest.rsplit_once('/') {
                Some((i, a)) => (i.to_string(), a.to_string()),
                None => {
                    return Some(respond_err(stream, 404, "not found"))}
            };
            match action.as_str() {
                "dismiss" | "deny" => match records::set_offer_status(&runtime.cfg.data_dir, &id, "dismissed") {
                    Ok(offer) => {
                        if offer["kind"].as_str() == Some("plugin_setup") {
                            if let Some(pid) = offer["plugin_id"].as_str().filter(|s| !s.is_empty()) {
                                let _ = crate::plugins::dismiss_recommendation(&runtime.cfg.data_dir, pid);
                            }
                        }
                        respond_json(stream, 200, &json!({"offer": offer}))
                    }
                    Err(e) => respond_err(stream, 400, &e),
                },
                "accept" | "approve" => {
                    // Look the offer up first; acceptance DOES the
                    // thing offered (install the app / library tool /
                    // stage or install built tool / create one-tap app),
                    // then marks the offer settled.
                    let offers = records::load_offers(&runtime.cfg.data_dir);
                    let Some(offer) = offers.iter().find(|o| o["id"].as_str() == Some(id.as_str())).cloned() else {
                        return Some(respond_err(stream, 404, "offer not found"));
                    };
                    if offer["status"].as_str() != Some("pending") {
                        return Some(respond_err(stream, 400, "that offer was already settled"));
                    }
                    let kind = offer["kind"].as_str().unwrap_or("");
                    let mut made: Option<Value> = None;
                    if kind == "install_app" || kind == "install_library_tool" {
                        let item_id = offer["item_id"].as_str().unwrap_or("");
                        let exists = {
                            let lib = state.library.lock().unwrap();
                            lib.get(item_id).is_some()
                        };
                        if !exists {
                            return Some(respond_err(stream, 404, "library item not found"));
                        }
                        // A routine brings the tools its steps use.
                        let mut ids = {
                            let lib = state.library.lock().unwrap();
                            lib.get(item_id).map(|i| crate::upkeep::named_tools(&lib, &i.instructions)).unwrap_or_default()
                        };
                        ids.push(item_id.to_string());
                        library::with_suite_lock(&runtime.cfg.data_dir, || {
                            let mut suite = library::load_suite(&runtime.cfg.data_dir);
                            for id in &ids {
                                suite.install(id);
                            }
                            library::save_suite(&runtime.cfg.data_dir, &suite);
                        });
                        made = Some(json!({"installed": item_id}));
                    } else if kind == "build_tool" {
                        if let Some(pkg_id) = offer["tool_package_id"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                        {
                            let Some(pkg) = tool_builder::get_tool_package(&root_cfg.data_dir, pkg_id) else {
                                return Some(respond_err(stream, 404, "tool package not found"));
                            };
                            if !pkg.test_report.all_passed {
                                return Some(respond_err(stream, 400, "tool package failed tests"));
                            }
                            let outcome = if !pkg.decision_id.is_empty() {
                                if let Ok((dec, _)) =
                                    records::resolve_decision(&runtime.cfg, &pkg.decision_id, true)
                                {
                                    let mut lib = state.library.lock().unwrap();
                                    let out = tool_builder::settle_tool_offer_decision(
                                        &root_cfg.data_dir,
                                        &runtime.cfg.data_dir,
                                        &mut lib,
                                        &dec,
                                        true,
                                    );
                                    let _ = records::set_decision_outcome(
                                        &runtime.cfg.data_dir,
                                        &pkg.decision_id,
                                        &out,
                                    );
                                    out
                                } else {
                                    let mut lib = state.library.lock().unwrap();
                                    tool_builder::settle_tool_offer_decision(
                                        &root_cfg.data_dir,
                                        &runtime.cfg.data_dir,
                                        &mut lib,
                                        &json!({ "tool_package_id": pkg.id }),
                                        true,
                                    )
                                }
                            } else {
                                let mut lib = state.library.lock().unwrap();
                                tool_builder::settle_tool_offer_decision(
                                    &root_cfg.data_dir,
                                    &runtime.cfg.data_dir,
                                    &mut lib,
                                    &json!({ "tool_package_id": pkg.id }),
                                    true,
                                )
                            };
                            made = Some(json!({"tool_package_id": pkg.id, "outcome": outcome}));
                        } else {
                            let name = offer["tool_name"]
                                .as_str()
                                .or_else(|| offer["name"].as_str())
                                .unwrap_or("");
                            let description = offer["tool_description"]
                                .as_str()
                                .or_else(|| offer["detail"].as_str())
                                .unwrap_or("");
                            let params = string_list(&offer["params"]);
                            let source = offer["source"].as_str().unwrap_or("").to_string();
                            let tests = match parse_tool_tests(&offer["tests"]) {
                                Ok(t) => t,
                                Err(e) => return Some(respond_err(stream, 400, &e)),
                            };
                            match tool_builder::stage_tool_for_approval(
                                &root_cfg.data_dir,
                                &runtime.cfg,
                                &person.id,
                                "",
                                name,
                                description,
                                params,
                                source,
                                tests,
                            ) {
                                Ok(pkg) => {
                                    proactive_offers::emit_notification(
                                        &runtime.cfg.data_dir,
                                        Some(&state.events),
                                        &person.id,
                                        "approval_parked",
                                        &format!("Would this help? New tool: {}", pkg.name),
                                        &format!(
                                            "{}/{} sandbox tests passed. Approve to install and share.",
                                            pkg.test_report.passed, pkg.test_report.total
                                        ),
                                        "decision",
                                        &pkg.decision_id,
                                    );
                                    made = Some(json!({
                                        "staged_tool": pkg.to_json(),
                                        "decision_id": pkg.decision_id,
                                    }));
                                }
                                Err(e) => return Some(respond_err(stream, 400, &e)),
                            }
                        }
                    } else if kind == "plugin_setup" {
                        let pid = offer["plugin_id"].as_str().unwrap_or("").trim();
                        if !pid.is_empty() {
                            if let Some(spec) =
                                crate::plugins::find_plugin_for_person(&runtime.cfg.data_dir, pid)
                            {
                                if spec.local_ready {
                                    let _ = crate::plugins::toggle_plugin(
                                        &runtime.cfg.data_dir,
                                        pid,
                                        Some(true),
                                        None,
                                    );
                                }
                            }
                            made = Some(json!({ "plugin_id": pid, "open_plugins": true }));
                        }
                    } else if kind == "share_workflow" {
                        let mut lib = state.library.lock().unwrap();
                        match crate::upkeep::publish_workflow(&mut lib, &offer, &person.id) {
                            Ok(item) => {
                                lib.save(&root_cfg.data_dir);
                                library::with_suite_lock(&runtime.cfg.data_dir, || {
                                    let mut suite = library::load_suite(&runtime.cfg.data_dir);
                                    suite.install(&item.id);
                                    library::save_suite(&runtime.cfg.data_dir, &suite);
                                });
                                made = Some(item.to_json());
                            }
                            Err(e) => return Some(respond_err(stream, 400, &e)),
                        }
                    } else if kind == "repeat_task" {
                        let template = offer["template"].as_str().unwrap_or("");
                        let short: String = template.chars().take(48).collect();
                        let name = format!("One-tap: {short}");
                        let mut lib = state.library.lock().unwrap();
                        let same = lib.items.iter().find(|i| i.kind == "app" && i.template == template).cloned();
                        match same.map(Ok).unwrap_or_else(|| lib.publish_app(
                            &name,
                            "Created from an offer: work this person kept asking for, as a one-tap app.",
                            template.to_string(),
                            Vec::new(),
                            &person.id,
                        )) {
                            Ok(item) => {
                                lib.save(&root_cfg.data_dir);
                                library::with_suite_lock(&runtime.cfg.data_dir, || {
                                    let mut suite =
                                        library::load_suite(&runtime.cfg.data_dir);
                                    suite.install(&item.id);
                                    library::save_suite(&runtime.cfg.data_dir, &suite);
                                });
                                made = Some(item.to_json());
                            }
                            Err(e) => {
                                return Some(respond_err(stream, 400, &e))}
                        }
                    }
                    match records::set_offer_status(&runtime.cfg.data_dir, &id, "accepted") {
                        Ok(offer) => respond_json(
                            stream,
                            200,
                            &json!({"offer": offer, "made": made}),
                        ),
                        Err(e) => respond_err(stream, 400, &e),
                    }
                }
                _ => respond_err(stream, 404, "not found"),
            }
        }
        ("GET", "/api/import/sources") => respond_json(
            stream,
            200,
            &json!({ "sources": crate::import::list(&root_cfg.data_dir) }),
        ),
        ("POST", "/api/import/sources") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match crate::import::save_and_run(&root_cfg.data_dir, &person.id, &parsed) {
                Ok(v) => {
                    let _ = crate::signal_triggers::scan_imported_tables_for_signals(
                        &live_root_cfg(state),
                        &state.library,
                        true,
                    );
                    respond_json(stream, 200, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/import/sources/") && path.ends_with("/run") => {
            let name = percent_decode(path.trim_start_matches("/api/import/sources/").trim_end_matches("/run"));
            match crate::import::run_now(&root_cfg.data_dir, &person.id, &name) {
                Ok(v) => {
                    let _ = crate::signal_triggers::scan_imported_tables_for_signals(
                        &live_root_cfg(state),
                        &state.library,
                        true,
                    );
                    respond_json(stream, 200, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("DELETE", path) if path.starts_with("/api/import/sources/") => {
            let name = percent_decode(path.trim_start_matches("/api/import/sources/"));
            match crate::import::forget(&root_cfg.data_dir, &name) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true })),
                Ok(false) => respond_err(stream, 404, "no such source"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // One-file company preset: GET exports this box's customizations; POST previews
        // ({"preset": {...}}) or applies ({"preset": {...}, "apply": true}) one. Admins only.
        (m, "/api/company/preset") if m == "GET" || m == "POST" => {
            if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                return Some(respond_err(stream, 403, "forbidden: only admins can export or apply a company preset"));
            }
            if m == "GET" {
                let name = query_param(&req.query, "name").unwrap_or_else(|| "company".into());
                return Some(respond_json(stream, 200, &preset::export(&root_cfg.data_dir, &name, records::now_millis())));
            }
            let body: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let apply = body["apply"].as_bool() == Some(true);
            let res = if apply { preset::apply(&root_cfg.data_dir, &body["preset"]) } else { preset::preview(&root_cfg.data_dir, &body["preset"]) };
            match res {
                Ok(plan) => {
                    if apply {
                        *state.library.lock().unwrap_or_else(|p| p.into_inner()) = library::Library::load(&root_cfg.data_dir);
                    }
                    let files: Vec<Value> = plan.iter().map(|(p, s)| json!({"file": p, "state": s})).collect();
                    respond_json(stream, 200, &json!({"applied": apply, "files": files}))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Company Org Structure (`company/org.json`): teams, reporting lines, role-to-permission map.
        ("GET", "/api/company/org") => {
            let org = crate::company_org::load_org(&root_cfg.data_dir);
            respond_json(stream, 200, &org.to_json())
        }
        ("PUT" | "POST", "/api/company/org") => {
            if auth_enforced
                && !principal.is_some_and(|p| {
                    auth::role_has_permission(
                        &root_cfg.data_dir,
                        p.effective_role_name(),
                        crate::company_org::PERM_ADMIN,
                    )
                })
            {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: only admins can update company org structure",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match crate::company_org::update_org(&root_cfg.data_dir, &parsed) {
                Ok(org) => respond_json(stream, 200, &org.to_json()),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/company/memory") => {
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            let allowed = company_db::allowed_client_ids_for_memory_for_person(
                &root_cfg.data_dir,
                &person.id,
                &caller_role_name,
            );
            let caller_role = auth::Role::parse_strict(&caller_role_name).unwrap_or(auth::Role::Member);
            // A note with a question open about it says so; what the nightly check took out can be put back.
            let flags = crate::memory_keeper::flags(&root_cfg.data_dir);
            let entries: Vec<Value> = company_db::list_company_memory_for_person(
                &root_cfg.data_dir,
                &person.id,
                &caller_role_name,
                &allowed,
            )
            .into_iter()
            .map(|e| {
                let mut j = e.to_json();
                if let Some(f) = flags.get(&e.id) {
                    j["flag"] = json!(f);
                }
                j
            })
            .collect();
            let can_write = auth::role_has_permission(
                &root_cfg.data_dir,
                &caller_role_name,
                crate::company_org::PERM_WRITE_COMPANY_MEMORY,
            );
            respond_json(
                stream,
                200,
                &json!({
                    "entries": entries,
                    "tidied": crate::memory_keeper::tidied(&root_cfg.data_dir, caller_role, &allowed),
                    "role": caller_role_name,
                    "can_write": can_write,
                }),
            )
        }
        ("POST", path) if path.starts_with("/api/company/memory/") && path.ends_with("/restore") => {
            let id = percent_decode(path.trim_start_matches("/api/company/memory/").trim_end_matches("/restore")).trim().to_string();
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::memory_keeper::restore(&root_cfg.data_dir, caller_role, &id) {
                Ok(entry) => respond_json(stream, 200, &json!({ "entry": entry.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/company/memory") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            let category = parsed["category"].as_str().unwrap_or("fact");
            let scope = parsed["scope"].as_str().unwrap_or("company");
            let content = parsed["content"].as_str().unwrap_or("");
            match company_db::add_company_memory_for_person(
                &root_cfg.data_dir,
                &caller_role_name,
                &person.id,
                category,
                scope,
                content,
                "typed",
            ) {
                Ok(entry) => respond_json(stream, 201, &json!({ "entry": entry.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("DELETE", path) if path.starts_with("/api/company/memory/") => {
            let id = percent_decode(path.trim_start_matches("/api/company/memory/"))
                .trim()
                .to_string();
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            match company_db::delete_company_memory_for_person(&root_cfg.data_dir, &caller_role_name, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "company memory entry not found"),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("PATCH", path) if path.starts_with("/api/company/memory/") => {
            let id = percent_decode(path.trim_start_matches("/api/company/memory/"));
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            match company_db::update_company_memory_for_person(
                &root_cfg.data_dir,
                &caller_role_name,
                &id,
                parsed["category"].as_str(),
                parsed["scope"].as_str(),
                parsed["content"].as_str(),
            ) {
                Ok(Some(entry)) => respond_json(stream, 200, &json!({ "entry": entry.to_json() })),
                Ok(None) => respond_err(stream, 404, "company memory entry not found"),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/company/shared-systems") => {
            let systems = crate::pc_inventory::load_shared_systems(&root_cfg.data_dir);
            respond_json(stream, 200, &json!({ "ok": true, "systems": systems }))
        }
        ("GET", "/api/onboarding/interview") => {
            respond_json(
                stream,
                200,
                &crate::company_workflows::get_interview_status(&runtime.cfg.data_dir, person),
            )
        }
        ("POST", "/api/onboarding/interview") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::company_workflows::submit_interview(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                caller_role,
                person,
                &parsed,
            ) {
                Ok(res) => respond_json(stream, 200, &res),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/company/workflows/intake") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::company_workflows::intake_paper_or_phone(
                &root_cfg.data_dir,
                &runtime.cfg,
                caller_role,
                person,
                &parsed,
            ) {
                Ok(wf) => respond_json(stream, 201, &json!({ "ok": true, "workflow": wf.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/company/workflows") => {
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            let allowed = company_db::allowed_client_ids_for_memory_for_person(
                &root_cfg.data_dir,
                &person.id,
                &caller_role_name,
            );
            let workflows: Vec<Value> = crate::company_workflows::list_workflows_for_person(
                &root_cfg.data_dir,
                &person.id,
                &caller_role_name,
                &allowed,
            )
            .into_iter()
            .map(|w| w.to_json())
            .collect();
            respond_json(
                stream,
                200,
                &json!({
                    "workflows": workflows,
                    "role": caller_role_name,
                    "can_write": auth::role_has_permission(&root_cfg.data_dir, &caller_role_name, crate::company_org::PERM_MANAGE_WORKFLOWS),
                }),
            )
        }
        ("GET", path) if path.starts_with("/api/company/workflows/") => {
            let id = percent_decode(path.trim_start_matches("/api/company/workflows/"))
                .trim()
                .to_string();
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            let allowed = company_db::allowed_client_ids_for_memory(
                &root_cfg.data_dir,
                &person.id,
                caller_role,
            );
            match crate::company_workflows::get_workflow_for(
                &root_cfg.data_dir,
                caller_role,
                &allowed,
                &id,
            ) {
                Some(wf) => respond_json(stream, 200, &json!({ "workflow": wf.to_json() })),
                None => respond_err(stream, 404, "company workflow not found"),
            }
        }
        ("POST", "/api/company/workflows") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::company_workflows::save_workflow(
                &root_cfg.data_dir,
                caller_role,
                &person.id,
                &parsed,
            ) {
                Ok(wf) => respond_json(stream, 201, &json!({ "workflow": wf.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", path) if path.starts_with("/api/company/workflows/") && path.ends_with("/link") => {
            let id = percent_decode(
                path.trim_start_matches("/api/company/workflows/")
                    .trim_end_matches("/link"),
            )
            .trim()
            .to_string();
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            let tool_id = parsed["library_tool_id"]
                .as_str()
                .or_else(|| parsed["tool_id"].as_str())
                .unwrap_or("");
            match crate::company_workflows::link_tool(
                &root_cfg.data_dir,
                caller_role,
                &id,
                tool_id,
                parsed["state"].as_str(),
            ) {
                Ok(Some(wf)) => respond_json(stream, 200, &json!({ "workflow": wf.to_json() })),
                Ok(None) => respond_err(stream, 404, "company workflow not found"),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("PATCH", path) if path.starts_with("/api/company/workflows/") => {
            let id = percent_decode(path.trim_start_matches("/api/company/workflows/"))
                .trim()
                .to_string();
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::company_workflows::update_workflow(
                &root_cfg.data_dir,
                caller_role,
                &id,
                &parsed,
            ) {
                Ok(Some(wf)) => respond_json(stream, 200, &json!({ "workflow": wf.to_json() })),
                Ok(None) => respond_err(stream, 404, "company workflow not found"),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("DELETE", path) if path.starts_with("/api/company/workflows/") => {
            let id = percent_decode(path.trim_start_matches("/api/company/workflows/"))
                .trim()
                .to_string();
            let caller_role = if auth_enforced {
                principal.map(|p| p.role).unwrap_or(auth::Role::Member)
            } else {
                auth::Role::Admin
            };
            match crate::company_workflows::delete_workflow(&root_cfg.data_dir, caller_role, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "company workflow not found"),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/company/db") => {
            let table = query_param(&req.query, "table").unwrap_or_else(|| "summary".to_string());
            let q = query_param(&req.query, "q")
                .or_else(|| query_param(&req.query, "query"))
                .filter(|s| !s.trim().is_empty());
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(50);
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            let people = state.people.read().unwrap().clone();
            let lib = state.library.lock().unwrap().clone();
            match company_db::query_company_db_for_person(
                &root_cfg.data_dir,
                root_cfg,
                &people,
                &lib,
                &person.id,
                &caller_role_name,
                &table,
                q.as_deref(),
                limit,
            ) {
                Ok(res) => respond_json(stream, 200, &res),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/company/db/query") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let table = parsed["table"].as_str().unwrap_or("summary");
            let q = parsed["query"]
                .as_str()
                .or_else(|| parsed["q"].as_str())
                .filter(|s| !s.trim().is_empty());
            let limit = parsed["limit"].as_u64().unwrap_or(50) as usize;
            let caller_role_name = if auth_enforced {
                principal
                    .map(|p| p.effective_role_name().to_string())
                    .unwrap_or_else(|| "member".to_string())
            } else {
                "admin".to_string()
            };
            let people = state.people.read().unwrap().clone();
            let lib = state.library.lock().unwrap().clone();
            match company_db::query_company_db_for_person(
                &root_cfg.data_dir,
                root_cfg,
                &people,
                &lib,
                &person.id,
                &caller_role_name,
                table,
                q,
                limit,
            ) {
                Ok(res) => respond_json(stream, 200, &res),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/company/handoffs") => {
            let is_admin = !auth_enforced || principal.is_some_and(|p| p.role.is_admin());
            let audit = query_param(&req.query, "view").as_deref() == Some("audit");
            if audit && !is_admin {
                return Some(respond_err(stream, 403, "forbidden: only admins can audit all company handoffs"));
            }
            let status_filter = query_param(&req.query, "status").map(|s| s.trim().to_ascii_lowercase());
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(200)
                .min(500);
            let mut rows = crate::agent_handoff::list_handoffs_for(&root_cfg.data_dir, &person.id, is_admin);
            if let Some(ref want) = status_filter {
                if !want.is_empty() {
                    rows.retain(|r| r.status.eq_ignore_ascii_case(want));
                }
            }
            if rows.len() > limit {
                rows = rows.split_off(rows.len() - limit);
            }
            let json_rows: Vec<Value> = rows.iter().map(|r| r.to_json()).collect();
            respond_json(stream, 200, &json!({ "person": person.id, "handoffs": json_rows }))
        }
        ("GET", path) if path.starts_with("/api/company/handoffs/") => {
            let is_admin = !auth_enforced || principal.is_some_and(|p| p.role.is_admin());
            let id = percent_decode(path.trim_start_matches("/api/company/handoffs/")).trim().to_string();
            match crate::agent_handoff::get_handoff_for(&root_cfg.data_dir, &id, &person.id, is_admin) {
                Ok(r) => respond_json(stream, 200, &json!({ "handoff": r.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/company/handoffs") => {
            let mut parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            crate::tools::strip_server_keys(&mut parsed);
            if let Some(tid) = parsed["thread_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                parsed["_thread"] = json!(tid);
            }
            let sender_cfg = effective_cfg(state, runtime);
            let sender_ctx = ToolCtx {
                library: state.library.clone(),
                root_data_dir: root_cfg.data_dir.clone(),
                person_id: person.id.clone(),
            };
            match crate::agent_handoff::execute_tool(&sender_cfg, &sender_ctx, &parsed) {
                Ok(out) => respond_json(stream, 201, &json!({ "ok": true, "result": out })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/company/handoffs/") && path.ends_with("/reply") => {
            let is_admin = !auth_enforced || principal.is_some_and(|p| p.role.is_admin());
            let id = percent_decode(
                path.trim_start_matches("/api/company/handoffs/")
                    .trim_end_matches("/reply"),
            )
            .trim()
            .to_string();
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let answer = parsed["answer"].as_str().unwrap_or("");
            let status_override = parsed["status"].as_str();
            match crate::agent_handoff::reply_to_handoff(
                root_cfg,
                &id,
                &person.id,
                is_admin,
                answer,
                status_override,
            ) {
                Ok(r) => respond_json(stream, 200, &json!({ "ok": true, "handoff": r.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/tools") => {
            let packages: Vec<Value> = tool_builder::list_tool_packages(&root_cfg.data_dir)
                .into_iter()
                .map(|p| p.to_json())
                .collect();
            let lib = state.library.lock().unwrap().clone();
            let suite = library::load_suite(&runtime.cfg.data_dir);
            let library_tools: Vec<Value> = lib
                .items
                .iter()
                .filter(|i| i.kind == "tool")
                .map(|i| i.to_json())
                .collect();
            let installed_tool_ids: Vec<String> = suite
                .resolved(&lib)
                .into_iter()
                .filter(|i| i.kind == "tool")
                .map(|i| i.id)
                .collect();
            respond_json(
                stream,
                200,
                &json!({
                    "packages": packages,
                    "library_tools": library_tools,
                    "installed_tool_ids": installed_tool_ids,
                }),
            )
        }
        ("POST", "/api/tools/test") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let params = string_list(&parsed["params"]);
            let source = parsed["source"].as_str().unwrap_or("");
            let tests = match parse_tool_tests(&parsed["tests"]) {
                Ok(t) => t,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match tool_builder::verify_and_test_tool(&root_cfg.data_dir, &params, source, &tests) {
                Ok(report) => respond_json(stream, 200, &json!({ "report": report.to_json() })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/tools/build") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let name = parsed["name"].as_str().unwrap_or("");
            let description = parsed["description"].as_str().unwrap_or("");
            let params = string_list(&parsed["params"]);
            let source = parsed["source"].as_str().unwrap_or("").to_string();
            let thread_id = parsed["thread_id"].as_str().unwrap_or("");
            let tests = match parse_tool_tests(&parsed["tests"]) {
                Ok(t) => t,
                Err(e) => return Some(respond_err(stream, 400, &e)),
            };
            match tool_builder::stage_tool_for_approval(
                &root_cfg.data_dir,
                &runtime.cfg,
                &person.id,
                thread_id,
                name,
                description,
                params,
                source,
                tests,
            ) {
                Ok(pkg) => {
                    proactive_offers::emit_notification(
                        &runtime.cfg.data_dir,
                        Some(&state.events),
                        &person.id,
                        "approval_parked",
                        &format!("Would this help? New tool: {}", pkg.name),
                        &format!(
                            "{}/{} sandbox tests passed. Approve to install and share.",
                            pkg.test_report.passed, pkg.test_report.total
                        ),
                        "decision",
                        &pkg.decision_id,
                    );
                    respond_json(
                        stream,
                        201,
                        &json!({ "package": pkg.to_json(), "decision_id": pkg.decision_id }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/tools/") && path.ends_with("/run") => {
            let raw_id = path
                .strip_prefix("/api/tools/")
                .and_then(|rest| rest.strip_suffix("/run"))
                .unwrap_or("");
            let id = percent_decode(raw_id).trim().to_string();
            if id.is_empty() {
                return Some(respond_err(stream, 404, "tool not found"));
            }
            let item = {
                let lib = state.library.lock().unwrap();
                lib.get(&id)
            };
            let Some(item) = item else {
                return Some(respond_err(stream, 404, "tool not found"));
            };
            if !matches!(item.kind.as_str(), "tool" | "skill") || item.builtin {
                return Some(respond_err(stream, 400, "that library item is not a runnable tool"));
            }
            let suite = library::load_suite(&runtime.cfg.data_dir);
            if !suite.installed.iter().any(|x| x == &item.id) {
                return Some(respond_err(stream, 403, "that tool is not installed in your suite"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => {
                        return Some(respond_err(stream, 400, "request body is not valid JSON"));
                    }
                }
            };
            let scalar_str = |v: &Value| -> String {
                match v {
                    Value::String(s) => s.clone(),
                    Value::Number(n) => n.to_string(),
                    Value::Bool(b) => b.to_string(),
                    _ => String::new(),
                }
            };
            let values: Vec<String> = if let Some(arr) = parsed["args"].as_array() {
                arr.iter().map(scalar_str).collect()
            } else {
                let arg_obj = if parsed["args"].is_object() {
                    &parsed["args"]
                } else {
                    &parsed
                };
                item.params
                    .iter()
                    .map(|p| scalar_str(&arg_obj[p.as_str()]))
                    .collect()
            };
            match skills::run_library_skill(&runtime.cfg, &item.source, &values) {
                Ok(output) => {
                    state.search_cache.invalidate(&person.id);
                    respond_json(
                        stream,
                        200,
                        &json!({ "ok": true, "id": item.id, "output": output }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/notifications") => {
            let mut items = proactive_offers::load_notifications(&runtime.cfg.data_dir);
            items.reverse();
            let unread_count = items.iter().filter(|n| !n.read).count();
            let list: Vec<Value> = items.into_iter().map(|n| n.to_json()).collect();
            respond_json(
                stream,
                200,
                &json!({ "notifications": list, "unread_count": unread_count }),
            )
        }
        ("POST", path) if path.starts_with("/api/notifications/") && path.ends_with("/read") => {
            let raw_id = path
                .strip_prefix("/api/notifications/")
                .and_then(|rest| rest.strip_suffix("/read"))
                .unwrap_or("");
            let id = percent_decode(raw_id).trim().to_string();
            match proactive_offers::mark_notification_read(&runtime.cfg.data_dir, &id) {
                Ok(item) => respond_json(stream, 200, &json!({ "notification": item.to_json() })),
                Err(e) if e == "notification not found" => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // What a phone needs to subscribe to this person's alerts, and what a woken phone should show.
        ("GET", "/api/push/key") => match crate::phone::public_key(&runtime.cfg.data_dir) {
            Ok(key) => respond_json(stream, 200, &json!({ "key": key })),
            Err(e) => respond_err(stream, 500, &e),
        },
        ("GET", "/api/push/alerts") => respond_json(stream, 200, &json!({ "alerts": crate::phone::alerts(&runtime.cfg.data_dir) })),
        ("GET", "/api/push/subscriptions") => {
            let subs: Vec<Value> = proactive_offers::list_push_subscriptions(&runtime.cfg.data_dir)
                .into_iter()
                .map(|s| s.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "subscriptions": subs }))
        }
        ("POST", "/api/push/subscribe") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let channel = parsed["channel"].as_str().unwrap_or("web_push");
            let endpoint = parsed["endpoint"].as_str().unwrap_or("");
            let label = parsed["label"].as_str().unwrap_or("");
            match proactive_offers::add_push_subscription(
                &runtime.cfg.data_dir,
                channel,
                endpoint,
                label,
            ) {
                Ok(sub) => respond_json(stream, 201, &json!({ "subscription": sub.to_json() })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("DELETE", "/api/push/subscribe") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| query_param(&req.query, "id"))
                .unwrap_or_default();
            match proactive_offers::remove_push_subscription(&runtime.cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "push subscription not found"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("DELETE", path) if path.starts_with("/api/push/subscribe/") => {
            let id = percent_decode(path.trim_start_matches("/api/push/subscribe/"))
                .trim()
                .to_string();
            match proactive_offers::remove_push_subscription(&runtime.cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "push subscription not found"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Scoped API Keys (/api/keys*)
        ("GET", "/api/keys") => {
            let keys: Vec<Value> = auth::list_api_keys(&root_cfg.data_dir)
                .into_iter()
                .map(|k| k.to_public_json())
                .collect();
            respond_json(stream, 200, &json!({ "keys": keys }))
        }
        ("POST", "/api/keys") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let name = parsed["name"].as_str().unwrap_or("");
            let scopes = string_list(&parsed["scopes"]);
            let target_person_id = parsed["person_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&person.id);
            let role = if let Some(r_str) = parsed["role"].as_str().filter(|s| !s.trim().is_empty()) {
                match auth::Role::parse_strict(r_str) {
                    Some(r) => r,
                    None => return Some(respond_err(stream, 400, "invalid role")),
                }
            } else {
                let users = state.auth.list_users();
                if let Some(u) = users.iter().find(|u| u.person_id == target_person_id) {
                    u.role
                } else {
                    let people = state.people.read().unwrap();
                    people
                        .people
                        .iter()
                        .find(|p| p.id == target_person_id)
                        .map(|p| auth::Role::parse_lenient(&p.role))
                        .unwrap_or(auth::Role::Admin)
                }
            };
            let expires_at_ms = parsed["expires_at_ms"].as_u64();
            match auth::create_api_key(
                &root_cfg.data_dir,
                name,
                target_person_id,
                role,
                &scopes,
                expires_at_ms,
            ) {
                Ok((rec, raw_key)) => {
                    let mut out = rec.to_public_json();
                    out["key"] = json!(raw_key);
                    out["api_key"] = rec.to_public_json();
                    respond_json(stream, 201, &out)
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("DELETE", path) if path.starts_with("/api/keys/") => {
            let id = percent_decode(path.trim_start_matches("/api/keys/"))
                .trim()
                .to_string();
            match auth::revoke_api_key(&root_cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "API key not found"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Outbound Webhook Subscriptions (/api/webhooks/subscriptions*)
        ("GET", "/api/webhooks/subscriptions") => {
            let subs: Vec<Value> = connectors::list_webhook_subscriptions(&root_cfg.data_dir)
                .into_iter()
                .map(|s| s.to_public_json())
                .collect();
            respond_json(stream, 200, &json!({ "subscriptions": subs }))
        }
        ("POST", "/api/webhooks/subscriptions") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match connectors::create_webhook_subscription(&root_cfg.data_dir, &parsed) {
                Ok((sub, signing_secret)) => respond_json(
                    stream,
                    201,
                    &json!({
                        "subscription": sub.to_public_json(),
                        "signing_secret": signing_secret,
                    }),
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("DELETE", "/api/webhooks/subscriptions") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| query_param(&req.query, "id"))
                .unwrap_or_default();
            match connectors::delete_webhook_subscription(&root_cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "webhook subscription not found"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("DELETE", path) if path.starts_with("/api/webhooks/subscriptions/") => {
            let id = percent_decode(path.trim_start_matches("/api/webhooks/subscriptions/"))
                .trim()
                .to_string();
            match connectors::delete_webhook_subscription(&root_cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "deleted": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "webhook subscription not found"),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Self-Improvement / Evolution (/api/evolution/*)
        ("GET", "/api/evolution/scores") => {
            respond_json(stream, 200, &self_improve::score_summary(&root_cfg.data_dir))
        }
        ("GET", path) if path.starts_with("/api/evolution/history/") => {
            let id = percent_decode(path.trim_start_matches("/api/evolution/history/"))
                .trim()
                .to_string();
            if id.is_empty() {
                return Some(respond_err(stream, 400, "artifact_id is required"));
            }
            respond_json(
                stream,
                200,
                &self_improve::artifact_history(&root_cfg.data_dir, &id),
            )
        }
        ("POST", "/api/evolution/outcomes") => {
            let mut parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            if (auth_enforced && !principal.is_some_and(|p| p.role.is_admin()))
                || parsed
                    .get("person_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .is_none_or(|s| s.is_empty())
            {
                parsed["person_id"] = json!(person.id);
            }
            let Some(rec) = self_improve::OutcomeRecord::from_json(&parsed) else {
                return Some(respond_err(
                    stream,
                    400,
                    "invalid outcome payload: artifact_id is required",
                ));
            };
            let sum = {
                let mut lib = state.library.lock().unwrap();
                self_improve::record_outcome(&root_cfg.data_dir, Some(&mut lib), rec)
            };
            if let Some(prev_v) = sum.rolled_back_to {
                connectors::dispatch_event_webhooks(
                    &root_cfg.data_dir,
                    "evolution.rolled_back",
                    json!({
                        "artifact_id": sum.record.artifact_id,
                        "kind": sum.record.artifact_kind,
                        "rolled_back_to": prev_v,
                        "reason": sum.rollback_reason,
                        "person_id": sum.record.person_id,
                    }),
                );
            }
            respond_json(stream, 200, &sum.to_json())
        }
        ("POST", "/api/evolution/cases") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let Some(case) = self_improve::ReplayCase::from_json(&parsed) else {
                return Some(respond_err(
                    stream,
                    400,
                    "invalid replay case: artifact_id is required",
                ));
            };
            match self_improve::add_replay_case(&root_cfg.data_dir, case) {
                Ok(saved) => respond_json(stream, 201, &json!({ "case": saved.to_json() })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/evolution/propose") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let artifact_id = parsed["artifact_id"].as_str().unwrap_or("").trim();
            if artifact_id.is_empty() {
                return Some(respond_err(stream, 400, "artifact_id is required"));
            }
            let eff = effective_cfg(state, runtime);
            let candidate_content = parsed["candidate_content"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let res = if let Some(cand) = candidate_content {
                let kind = parsed["kind"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        state
                            .library
                            .lock()
                            .unwrap()
                            .get(artifact_id)
                            .map(|i| i.kind)
                            .unwrap_or_else(|| {
                                if artifact_id == self_improve::DEFAULT_IMPROVER_ID {
                                    "improver".to_string()
                                } else {
                                    "tool".to_string()
                                }
                            })
                    });
                let params = {
                    let p = string_list(&parsed["candidate_params"]);
                    if p.is_empty() {
                        string_list(&parsed["params"])
                    } else {
                        p
                    }
                };
                let note = parsed["note"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("API proposed improvement");
                let mut lib = state.library.lock().unwrap();
                self_improve::evaluate_and_maybe_promote(
                    &root_cfg.data_dir,
                    &eff,
                    Some(&mut lib),
                    artifact_id,
                    &kind,
                    cand,
                    params,
                    &person.id,
                    note,
                )
            } else {
                let mut lib = state.library.lock().unwrap();
                self_improve::propose_improvement_with_model(
                    &eff,
                    &root_cfg.data_dir,
                    Some(&mut lib),
                    artifact_id,
                )
            };
            match res {
                Ok(ev) => {
                    if ev.promoted {
                        connectors::dispatch_event_webhooks(
                            &root_cfg.data_dir,
                            "evolution.promoted",
                            ev.to_json(),
                        );
                    }
                    respond_json(stream, 200, &ev.to_json())
                }
                Err(e) if e == NO_KEY_ERROR => respond_err(stream, 503, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/evolution/rollback") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let artifact_id = parsed["artifact_id"].as_str().unwrap_or("").trim();
            if artifact_id.is_empty() {
                return Some(respond_err(stream, 400, "artifact_id is required"));
            }
            let res = {
                let mut lib = state.library.lock().unwrap();
                self_improve::manual_rollback(&root_cfg.data_dir, Some(&mut lib), artifact_id)
            };
            match res {
                Ok(val) => {
                    connectors::dispatch_event_webhooks(
                        &root_cfg.data_dir,
                        "evolution.rolled_back",
                        json!({
                            "artifact_id": artifact_id,
                            "from_version": val["from_version"],
                            "to_version": val["to_version"],
                            "person_id": person.id,
                        }),
                    );
                    respond_json(stream, 200, &val)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Per-Task Quality Bars (/api/quality-bars*)
        ("GET", "/api/quality-bars") => {
            let bars: Vec<Value> = quality_bar::load_quality_bars(&runtime.cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "quality_bars": bars }))
        }
        ("GET", path) if path.starts_with("/api/quality-bars/") && !path.ends_with("/feedback") => {
            let family = percent_decode(path.trim_start_matches("/api/quality-bars/"))
                .trim()
                .to_string();
            match quality_bar::get_quality_bar(&runtime.cfg.data_dir, &family) {
                Some(bar) => respond_json(stream, 200, &json!({ "quality_bar": bar.to_json() })),
                None => respond_err(stream, 404, "quality bar not found"),
            }
        }
        ("POST", path)
            if path.starts_with("/api/quality-bars/") && path.ends_with("/feedback") =>
        {
            let raw_fam = path
                .strip_prefix("/api/quality-bars/")
                .and_then(|rest| rest.strip_suffix("/feedback"))
                .unwrap_or("");
            let family = percent_decode(raw_fam).trim().to_string();
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let action = parsed["action"].as_str().unwrap_or("");
            let note = parsed["note"].as_str();
            let add_criteria = string_list(&parsed["add_criteria"]);
            let recipe = parsed["recipe"].as_str();
            match quality_bar::apply_feedback(
                &runtime.cfg.data_dir,
                &family,
                action,
                note,
                add_criteria,
                recipe,
            ) {
                Ok(bar) => {
                    if bar.status == quality_bar::STATUS_ACCEPTED {
                        connectors::dispatch_event_webhooks(
                            &root_cfg.data_dir,
                            "quality_bar.accepted",
                            json!({
                                "task_family": bar.task_family,
                                "label": bar.label,
                                "person_id": person.id,
                                "accepted_run_id": bar.accepted_run_id,
                                "best_score": bar.best_score,
                                "accepted_recipe": bar.accepted_recipe,
                            }),
                        );
                    }
                    respond_json(stream, 200, &json!({ "quality_bar": bar.to_json() }))
                }
                Err(e) if e.starts_with("quality bar not found") => respond_err(stream, 404, &e),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Native Harness² Experience Memory (/api/company/lessons)
        ("GET", "/api/company/lessons") => {
            let query = query_param(&req.query, "query").unwrap_or_default();
            let domain = query_param(&req.query, "domain");
            let top = query_param(&req.query, "top")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(20);
            let lessons: Vec<Value> = harness_memory::recall_lessons(
                &root_cfg.data_dir,
                &query,
                domain.as_deref(),
                top,
            )
            .into_iter()
            .map(|l| l.to_json())
            .collect();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "count": lessons.len(),
                    "lessons": lessons,
                }),
            )
        }
        ("POST", "/api/company/lessons") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match harness_memory::record_lesson(&root_cfg.data_dir, &person.id, &parsed) {
                Ok(lesson) => respond_json(
                    stream,
                    201,
                    &json!({
                        "ok": true,
                        "lesson": lesson.to_json(),
                    }),
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        // Native Hindsight Memory Bank (/api/memory/hindsight*)
        ("GET", "/api/memory/hindsight") => {
            let query = query_param(&req.query, "query").unwrap_or_default();
            let kind = query_param(&req.query, "kind");
            let top = query_param(&req.query, "top")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(20);
            let all = query_param(&req.query, "all").is_some();
            let found = if all {
                hindsight_memory::memory_all(&runtime.cfg.data_dir)
            } else {
                hindsight_memory::memory_recall(&runtime.cfg.data_dir, &query, kind.as_deref(), top)
            };
            let links = if all { hindsight_memory::memory_links(&found, 3) } else { Vec::new() };
            let items: Vec<Value> = found.into_iter().map(|i| i.to_json()).collect();
            let counts = hindsight_memory::memory_counts(&runtime.cfg.data_dir);
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "items": items,
                    "links": links,
                    "counts": counts,
                    "embedder": crate::embed_model::current_name(),
                }),
            )
        }
        ("DELETE", path) if path.starts_with("/api/memory/hindsight/") => {
            let id = percent_decode(path.trim_start_matches("/api/memory/hindsight/"));
            match hindsight_memory::memory_forget(&runtime.cfg.data_dir, &id) {
                Ok(true) => respond_json(stream, 200, &json!({ "ok": true, "id": id })),
                Ok(false) => respond_err(stream, 404, "memory not found"),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("POST", "/api/memory/hindsight/retain") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match hindsight_memory::memory_retain(&runtime.cfg.data_dir, &parsed) {
                Ok(item) => respond_json(
                    stream,
                    201,
                    &json!({ "ok": true, "item": item.to_json() }),
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/memory/hindsight/reflect") => {
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => {
                        return Some(respond_err(stream, 400, "request body is not valid JSON"))
                    }
                }
            };
            let topic = parsed["topic"].as_str();
            let query = parsed["query"].as_str();
            match hindsight_memory::memory_reflect(&runtime.cfg.data_dir, topic, query) {
                Ok(val) => respond_json(stream, 200, &val),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        // Max-2-Per-Area Default Method Pack (/api/library/methods)
        ("GET", "/api/library/methods") => {
            respond_json(stream, 200, &library::default_method_pack_json())
        }
        // Shared Playbooks & Context-Aware Recommendations (/api/playbooks/*)
        ("GET", "/api/playbooks/recommendations") => {
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(6);
            let recommendations = crate::playbooks::recommend_for_person_dir(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                person,
                limit,
            )
            .into_iter()
            .map(|r| r.to_json())
            .collect::<Vec<_>>();
            let breakthroughs = crate::playbooks::load_breakthroughs(&root_cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect::<Vec<_>>();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "recommendations": recommendations,
                    "breakthroughs": breakthroughs,
                }),
            )
        }
        ("POST", "/api/playbooks/breakthroughs") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let title = parsed["title"].as_str().unwrap_or("");
            let summary = parsed["summary"].as_str().unwrap_or("");
            let prompt_template = parsed["prompt_template"]
                .as_str()
                .or_else(|| parsed["prompt"].as_str())
                .unwrap_or("");
            let roles: Vec<String> = parsed["target_roles"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_else(|| vec!["all".to_string()]);
            let tools: Vec<String> = parsed["required_tools"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            match crate::playbooks::share_breakthrough(
                &root_cfg.data_dir,
                title,
                summary,
                prompt_template,
                parsed["category"].as_str(),
                roles,
                tools,
                &person.id,
                &person.name,
                parsed["source_experiment_id"].as_str(),
            ) {
                Ok(item) => {
                    respond_json(stream, 201, &json!({ "ok": true, "breakthrough": item.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/playbooks/adopt") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let id = parsed["breakthrough_id"]
                .as_str()
                .or_else(|| parsed["id"].as_str())
                .unwrap_or("");
            match crate::playbooks::record_adoption(&root_cfg.data_dir, id, &person.id) {
                Ok(item) => {
                    respond_json(stream, 200, &json!({ "ok": true, "breakthrough": item.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Living 24h Context Synthesis (/api/context/*)
        ("GET", "/api/context/digest") => {
            let summary = crate::context_synthesis::digest_summary_json(&runtime.cfg.data_dir);
            respond_json(stream, 200, &json!({ "ok": true, "digest": summary }))
        }
        ("POST", "/api/context/synthesize") => {
            match crate::context_synthesis::synthesize_person_context(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                person,
            ) {
                Ok(d) => respond_json(stream, 200, &json!({ "ok": true, "digest": d.to_json() })),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("GET", "/api/context/files") => {
            let payload = crate::context_synthesis::context_files_payload(&runtime.cfg.data_dir);
            respond_json(stream, 200, &payload)
        }
        ("POST", "/api/context/pin") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let section = parsed["section"].as_str().unwrap_or("brief");
            let note = parsed["note"].as_str().unwrap_or("");
            match crate::context_synthesis::pin_context_note(&runtime.cfg.data_dir, section, note) {
                Ok(ov) => match crate::context_synthesis::synthesize_person_context(
                    &root_cfg.data_dir,
                    &runtime.cfg.data_dir,
                    person,
                ) {
                    Ok(d) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "digest": d.to_json(),
                            "pinned": ov.pinned.iter().map(|p| p.to_json()).collect::<Vec<_>>(),
                        }),
                    ),
                    Err(e) => respond_err(stream, 500, &e),
                },
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/context/forget") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let item = parsed["item"].as_str().unwrap_or("");
            match crate::context_synthesis::forget_context_item(&runtime.cfg.data_dir, item) {
                Ok(ov) => match crate::context_synthesis::synthesize_person_context(
                    &root_cfg.data_dir,
                    &runtime.cfg.data_dir,
                    person,
                ) {
                    Ok(d) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "digest": d.to_json(),
                            "forgotten": ov.forgotten,
                        }),
                    ),
                    Err(e) => respond_err(stream, 500, &e),
                },
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Self-Healing Integration & Resilience (/api/self-heal/*)
        ("GET", "/api/self-heal/status") => {
            let status = crate::self_heal::self_heal_status_json(&runtime.cfg.data_dir);
            respond_json(stream, 200, &status)
        }
        ("POST", "/api/self-heal/recover") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let integration = parsed["integration"].as_str().unwrap_or("").trim();
            let raw_err = parsed["error"].as_str().unwrap_or("").trim();
            if integration.is_empty() || raw_err.is_empty() {
                return Some(respond_err(
                    stream,
                    400,
                    "integration and error fields are required",
                ));
            }
            let create_ticket = parsed["create_ticket"].as_bool().unwrap_or(false);
            let explicit_kind = parsed["kind"]
                .as_str()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let is_mcp = explicit_kind == "mcp"
                || (explicit_kind.is_empty()
                    && (raw_err.to_ascii_lowercase().contains("mcp")
                        || raw_err.to_ascii_lowercase().contains("stdio")
                        || mcp::list_mcp_servers_json(
                            &runtime.cfg.data_dir,
                            &crate::load_workspace_policy(&runtime.cfg.data_dir),
                        )["servers"]
                            .as_array()
                            .map(|arr| {
                                arr.iter().any(|s| {
                                    s["id"].as_str() == Some(integration)
                                        || s["name"].as_str() == Some(integration)
                                })
                            })
                            .unwrap_or(false)));
            let outcome = if is_mcp {
                crate::self_heal::attempt_mcp_self_heal(
                    &root_cfg.data_dir,
                    &runtime.cfg,
                    Some(person),
                    integration,
                    raw_err,
                    create_ticket,
                )
            } else {
                crate::self_heal::attempt_connector_self_heal(
                    &root_cfg.data_dir,
                    &runtime.cfg,
                    Some(person),
                    integration,
                    raw_err,
                    create_ticket,
                )
            };
            respond_json(stream, 200, &outcome.to_json())
        }
        // Employee Growth Visibility & Experiment Submissions (/api/growth/*)
        ("GET", "/api/growth/overview") => {
            let bottlenecks = crate::growth_engine::load_bottlenecks(&root_cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect::<Vec<_>>();
            let experiments = crate::growth_engine::experiments_for(&root_cfg.data_dir, &person.id)
                .into_iter()
                .map(|e| e.to_json())
                .collect::<Vec<_>>();
            let breakthroughs = crate::playbooks::load_breakthroughs(&root_cfg.data_dir)
                .into_iter()
                .map(|b| b.to_json())
                .collect::<Vec<_>>();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "bottlenecks": bottlenecks,
                    "experiments": experiments,
                    "breakthroughs": breakthroughs,
                }),
            )
        }
        ("POST", "/api/growth/experiments") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let variants: Vec<String> = parsed["variants"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            match crate::growth_engine::create_experiment(
                &root_cfg.data_dir,
                parsed["bottleneck_id"].as_str().unwrap_or(""),
                parsed["title"].as_str().unwrap_or(""),
                parsed["hypothesis"].as_str().unwrap_or(""),
                parsed["channel"].as_str().unwrap_or("workflow"),
                variants,
                parsed["metric_name"].as_str(),
                parsed["metric_before"].as_f64(),
                parsed["swarm_id"].as_str(),
                &person.id,
            ) {
                Ok(exp) => {
                    respond_json(stream, 201, &json!({ "ok": true, "experiment": exp.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Start a batch of idea tests. Ergon works the numbers out from the company's data; the card follows.
        ("POST", "/api/growth/experiments/run") => {
            let Ok(parsed) = serde_json::from_slice::<Value>(&req.body) else {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            };
            let cfg = effective_cfg(state, runtime);
            let ctx = ToolCtx { library: state.library.clone(), root_data_dir: root_cfg.data_dir.clone(), person_id: person.id.clone() };
            let ideas = parsed["ideas"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            match crate::growth_engine::prepare_batch(
                &cfg,
                &ctx,
                parsed["goal"].as_str().unwrap_or(""),
                parsed["metric_name"].as_str().unwrap_or(""),
                ideas,
                parsed["budget_usd"].as_f64().unwrap_or(0.0),
                &parsed["measure"],
                &parsed["baseline_where"],
                &parsed["metric_before"],
            ) {
                Ok(batch) => {
                    let body = json!({"ok": true, "batch_id": batch.id, "experiment_ids": batch.experiment_ids, "metric_before": batch.metric_before, "baseline_rows": batch.baseline_rows});
                    std::thread::spawn(move || {
                        if let Err(e) = crate::growth_engine::run_batch(&cfg, &ctx, batch) {
                            eprintln!("idea tests did not finish: {e}");
                        }
                    });
                    respond_json(stream, 202, &body)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        // Ask for this week's growth ideas now (they also come on their own once a week).
        ("POST", "/api/growth/ideas/run") => {
            if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                return Some(respond_err(stream, 403, "forbidden: administrator role required"));
            }
            match growth_scout(state, records::now_millis(), true) {
                Ok(cards) => respond_json(stream, 200, &json!({"ok": true, "ideas": cards})),
                Err(e) => respond_json(stream, 200, &json!({"ok": true, "ideas": [], "note": e})),
            }
        }
        // 1-Click Task-to-Schedule Conversion (/api/routines/quick-schedule)
        ("POST", "/api/routines/quick-schedule") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "JSON object body is required")),
            };
            let prompt = parsed["prompt"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("");
            if prompt.is_empty() {
                return Some(respond_err(stream, 400, "prompt is required"));
            }
            let cadence_raw = parsed["cadence"]
                .as_str()
                .unwrap_or("daily")
                .trim()
                .to_ascii_lowercase();
            let schedule = match cadence_raw.as_str() {
                "weekdays" => "weekdays 08:30",
                "weekly" => "weekly mon 08:30",
                _ => "daily 08:30",
            };
            let name = parsed["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| crate::tools::truncate(prompt, 48));
            match routines::create_routine_with_options(
                &runtime.cfg.data_dir,
                &name,
                prompt,
                schedule,
                None,
                None,
                true,
            ) {
                Ok(routine) => respond_json(stream, 201, &json!({ "ok": true, "routine": routine })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        _ => return None,
    })
}


/// Looks for work worth a tool. When the model finds some, the person's own agent makes the tool in the background and
/// the "Would this help?" card shows up once it has passed its tests.
pub(super) fn analyze_and_stage(state: &AppState, runtime: &PersonRuntime, person_id: &str) -> Value {
    analyze_and_stage_excluding(state, runtime, person_id, &[])
}

pub(super) fn analyze_and_stage_excluding(
    state: &AppState,
    runtime: &PersonRuntime,
    person_id: &str,
    excluded_tasks: &[String],
) -> Value {
    let eff = effective_cfg(state, runtime);
    let lib = state.library.lock().unwrap().clone();
    let suite = library::load_suite(&runtime.cfg.data_dir);
    let analysis = proactive_offers::analyze_proactive_offers_excluding(
        &eff,
        person_id,
        &suite,
        &lib,
        Some(&state.events),
        excluded_tasks,
    );
    if let Some(brief) = analysis.proposed_tool.clone() {
        let ctx = ToolCtx { library: state.library.clone(), root_data_dir: state.cfg.data_dir.clone(), person_id: person_id.to_string() };
        proactive_offers::build_in_background(eff, ctx, brief, state.events.clone());
    }
    analysis.to_json()
}

/// Once a week the first administrator gets up to three "Try this?" cards from the company's own numbers.
/// `asked` skips the wait for the week, never the allowance.
pub(super) fn growth_scout(state: &AppState, now: u64, asked: bool) -> Result<Vec<Value>, String> {
    let admin = state.auth.list_users().into_iter().find(|u| u.role.is_admin() && !u.disabled).map(|u| u.person_id);
    let people = state.people.read().unwrap_or_else(|p| p.into_inner()).people.clone();
    // A computer with no accounts has one person: the cards are theirs.
    let person = admin.and_then(|id| people.iter().find(|p| p.id == id)).or(people.first()).cloned().ok_or("there is no one to ask yet")?;
    let runtime = runtime_for(state, &person);
    let owner = crate::growth_ideas::Owner { id: &person.id, dir: &runtime.cfg.data_dir, events: Some(&state.events) };
    crate::growth_ideas::look(&effective_cfg(state, &runtime), &state.cfg.data_dir, &owner, now, asked)
}
