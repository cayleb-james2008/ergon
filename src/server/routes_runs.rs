use super::*;

const GOAL_GRADE_PREFIX: &str = "goal-grade-";
static ASYNC_CHAT_SEQ: AtomicU64 = AtomicU64::new(1);

fn request_origin_from(req: &Request) -> String {
    if let Some(host) = req.host.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        format!("http://{host}")
    } else {
        "http://127.0.0.1:8787".to_string()
    }
}

/// A saved approval card shows how its decision ended, wherever it was answered.
fn show_settled_cards(thread: &mut Value, person_data_dir: &std::path::Path) {
    let decisions = records::load_decisions(person_data_dir);
    for message in thread["messages"].as_array_mut().into_iter().flatten() {
        for card in message["ui_cards"].as_array_mut().into_iter().flatten() {
            if card["kind"] != "PermissionGateCard" || card["status"] != "pending" {
                continue;
            }
            let ended = decisions
                .iter()
                .find(|d| d["id"] == card["decision_id"])
                .and_then(|d| Some((d["status"].as_str()?, d["outcome"].as_str().unwrap_or(""))))
                .filter(|(status, _)| *status != "pending");
            if let Some((status, outcome)) = ended {
                card["status"] = json!(card_end(status, outcome));
                // "Nothing happens until you say yes" is no longer true once it is answered.
                if card["impact"].as_str().is_some_and(|i| i.to_ascii_lowercase().contains("until you say yes")) {
                    card["impact"] = json!("");
                }
                // The title was written while the question was open.
                if card["title"].as_str().is_some_and(|t| t.to_ascii_lowercase().contains("needs your yes")) {
                    card["title"] = json!(if status == "approved" { "Approved" } else { "Not approved" });
                }
            }
        }
    }
    // The summary the agent wrote beside an approval card was written while the yes was open. Once it is
    // answered, that card says what the record says, whatever words the agent chose.
    for message in thread["messages"].as_array_mut().into_iter().flatten() {
        let ended = message["ui_cards"].as_array().into_iter().flatten()
            .filter(|c| c["kind"] == "PermissionGateCard")
            .find_map(|c| decisions.iter().find(|d| d["id"] == c["decision_id"] && (matches!(d["status"].as_str(), Some("approved" | "denied")) || d["outcome"] == SENT_BACK)));
        let Some(d) = ended else { continue };
        let approved = d["status"] == "approved";
        // Delivery results carry transport detail ("(HTTP 250, 579 bytes)"); a person reads the plain part.
        let outcome = d["outcome"].as_str().unwrap_or("").split(" (HTTP").next().unwrap_or("").trim().to_string();
        let sent_back = outcome == SENT_BACK;
        let sent = d["kind"] == "connector_delivery";
        let word = if approved { "Approved" } else if sent_back { "Sent back with changes" } else { "Not approved" };
        let settled_line = if sent_back || (approved && !outcome.is_empty()) { outcome.clone() } else if approved { "You said yes.".to_string() } else if sent { "You said no, so it was not sent.".to_string() } else { "You said no, so nothing was changed.".to_string() };
        for card in message["ui_cards"].as_array_mut().into_iter().flatten().filter(|c| c["kind"] == "SummaryCard") {
            card["status"] = json!(word);
            card["summary"] = json!(settled_line);
            for f in card["fields"].as_array_mut().into_iter().flatten() {
                if matches!(f["label"].as_str().map(|l| l.to_ascii_lowercase()).as_deref(), Some("state" | "status")) {
                    f["value"] = json!(word);
                }
            }
            if card["title"].as_str().is_some_and(|t| t.to_ascii_lowercase().contains("needs your yes")) {
                card["title"] = json!(word);
            }
            if sent && card["title"].as_str().is_some_and(|t| t.to_ascii_lowercase().contains("ready for approval")) {
                card["title"] = json!(if approved { "Email sent" } else { "Email not sent" });
            }
        }
        // The agent's words were written while the yes was open. An IT request is fully told by its card and the record.
        if message["role"] == "assistant" {
            message["content"] = json!(if d["kind"] == "it_change" || sent { settled_line } else { format!("{}\n\n{settled_line}", message["content"].as_str().unwrap_or("")).trim().to_string() });
        }
    }
}

fn settle_decision_for_card_action(
    state: &Arc<AppState>,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    decision_id: &str,
    approve: bool,
) -> Result<(Value, String), (u16, String)> {
    let root_cfg = &state.cfg;
    let (decision, outcome) = records::resolve_decision(&runtime.cfg, decision_id, approve)
        .map_err(|e| {
            let code = if e.contains("not found") { 404 } else { 400 };
            (code, e)
        })?;
    let (decision, outcome) =
        settle_tripwire_decision(state, runtime, person, &decision, approve)
            .unwrap_or((decision, outcome));
    let (decision, outcome) = settle_it_change(state, runtime, person, &decision, approve)
        .unwrap_or((decision, outcome));
    let (decision, outcome) =
        crate::harness_steward::settle_overlay_decision(&runtime.cfg.data_dir, &decision, approve)
            .unwrap_or((decision, outcome));
    let (decision, outcome) = if decision["kind"].as_str() == Some("mcp_tool_call") {
        let final_outcome = if approve {
            mcp::settle_mcp_decision(&runtime.cfg, &decision)
        } else {
            "You said no - MCP tool call was cancelled.".to_string()
        };
        let updated =
            records::set_decision_outcome(&runtime.cfg.data_dir, decision_id, &final_outcome)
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
                approve,
            )
        };
        let updated =
            records::set_decision_outcome(&runtime.cfg.data_dir, decision_id, &final_outcome)
                .unwrap_or(decision);
        (updated, final_outcome)
    } else if decision["kind"].as_str() == Some("plugin_action") {
        let final_outcome =
            crate::plugins::settle_plugin_action_decision(&runtime.cfg, &decision, approve);
        let updated =
            records::set_decision_outcome(&runtime.cfg.data_dir, decision_id, &final_outcome)
                .unwrap_or(decision);
        (updated, final_outcome)
    } else if decision["kind"].as_str() == Some("pc_work") {
        let final_outcome = crate::desktop_control::settle_pc_work(
            &root_cfg.data_dir,
            &person.id,
            &decision,
            approve,
        );
        let updated =
            records::set_decision_outcome(&runtime.cfg.data_dir, decision_id, &final_outcome)
                .unwrap_or(decision);
        (updated, final_outcome)
    } else if decision["kind"].as_str() == Some("cli_adapter") {
        let final_outcome =
            crate::cli_anything::settle_cli_adapter_decision(&runtime.cfg, &decision, approve);
        let updated =
            records::set_decision_outcome(&runtime.cfg.data_dir, decision_id, &final_outcome)
                .unwrap_or(decision);
        (updated, final_outcome)
    } else {
        (decision, outcome)
    };

    if decision["kind"].as_str() == Some("checkpoint") {
        if let Some(prun_id) = decision["pipeline_run_id"]
            .as_str()
            .filter(|s| !s.is_empty())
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
                "action": if approve { "approve" } else { "reject" }
            });
            if let Err(e) = pipelines::resume_pipeline(env, prun_id, &resume_body, true) {
                crate::logging::warn("ergon::decisions", &format!("the paused work did not continue: {e:?}"));
            }
        }
    } else if decision["kind"].as_str() == Some("connector_delivery") {
        if let Some(linked_run) =
            pipelines::find_run_by_checkpoint_id(&runtime.cfg.data_dir, decision_id)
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
                "action": if approve { "approve" } else { "reject" }
            });
            let _ = pipelines::resume_pipeline(env, &linked_run.run_id, &resume_body, true);
        }
    }

    let tid = decision["thread_id"].as_str().unwrap_or("");
    if !tid.is_empty() {
        let mut store = runtime.store.lock().unwrap();
        store.push(tid, "step", &settled_line(&decision, &outcome));
        if let Some(note) = crate::desktop_control::app_step_note(&decision, approve, &outcome) {
            store.push(tid, "assistant", &note);
        }
        if let Some(path) = decision["path"]
            .as_str()
            .filter(|_| decision["kind"] == "delete")
        {
            let settled = if !approve {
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
    continue_with_new_tool(state, person, runtime, &decision, &outcome);
    Ok((decision, outcome))
}

/// Build the shared execution environment for async pipeline workers.
/// After the person says yes to a tool their agent built mid-task, the task carries on with it,
/// instead of the person having to ask again.
pub(super) fn continue_with_new_tool(state: &AppState, person: &Person, runtime: &Arc<PersonRuntime>, decision: &Value, outcome: &str) {
    let tid = decision["thread_id"].as_str().unwrap_or("").to_string();
    let cfg = effective_cfg(state, runtime);
    if decision["kind"] != "tool_offer" || tid.is_empty() || !outcome.starts_with("Approved and installed") || !cfg.model_configured() {
        return;
    }
    let message = format!("Yes, use the new tool \"{}\" and finish what I asked.", decision["tool_name"].as_str().unwrap_or(""));
    next_turn(state, person, runtime, cfg, tid, message);
}

const SENT_BACK: &str = "You asked for a change first, so nothing was done.";

/// "Change something" on a card: the old ask closes, so the unchanged version can no longer be approved anywhere,
/// and the agent gets the note as its next instruction. False when nothing was started (the note is then only kept).
fn revise_pending(state: &AppState, person: &Person, runtime: &Arc<PersonRuntime>, tid: &str, id: &str, note: &str) -> bool {
    let Some(d) = records::load_decisions(&runtime.cfg.data_dir).into_iter().find(|d| d["id"] == id && d["status"] == "pending") else { return false };
    // A paused routine waits for its own answer; closing its question would leave it stuck.
    if d["pipeline_run_id"].as_str().is_some_and(|r| !r.is_empty()) {
        return false;
    }
    records::expire_decision(&runtime.cfg.data_dir, id, SENT_BACK);
    let cfg = effective_cfg(state, runtime);
    if tid.is_empty() || tid.starts_with("sp-") || !cfg.model_configured() {
        return false;
    }
    next_turn(state, person, runtime, cfg, tid.to_string(), format!("Change it first: {note}"));
    true
}

fn next_turn(state: &AppState, person: &Person, runtime: &Arc<PersonRuntime>, cfg: Config, tid: String, message: String) {
    let history = {
        let mut store = runtime.store.lock().unwrap();
        let h = store.history_json(&tid);
        store.push(&tid, "user", &message);
        h
    };
    let (live_runs, events, search_cache) = (state.live_runs.clone(), state.events.clone(), state.search_cache.clone());
    let (person, runtime) = (person.clone(), runtime.clone());
    let ctx = ToolCtx { library: state.library.clone(), root_data_dir: state.cfg.data_dir.clone(), person_id: person.id.clone() };
    std::thread::spawn(move || {
        let res = run_agent_with_options(&cfg, &ctx, &runtime.store, &tid, &message, &history, Some((&live_runs, &events, &person.id)), AgentLoopOptions::default());
        search_cache.invalidate(&person.id);
        if let Err(e) = res {
            runtime.store.lock().unwrap().push(&tid, "error", &e);
        }
    });
}

pub(super) fn pipeline_exec_env(
    state: &AppState,
    _person: &Person,
    runtime: &Arc<PersonRuntime>,
    ctx: &ToolCtx,
) -> pipelines::PipelineExecEnv {
    pipelines::PipelineExecEnv {
        cfg: effective_cfg(state, runtime),
        ctx: ctx.clone(),
        store: runtime.store.clone(),
        live_runs: state.live_runs.clone(),
        events: state.events.clone(),
        search_cache: state.search_cache.clone(),
    }
}

/// Build the JSON snapshot returned by `GET /api/runs/status` and the initial
/// `event: status` frame of `GET /api/runs/stream`, combining v0.39.0 multi-run
/// isolation (`runs[]` across concurrent chat + pipeline runs) with persisted
/// crash-recovery state (`recoverable_runs`, `recent_runs`, `model_configured`).
pub(super) fn runs_status_json(state: &AppState, person: &Person, runtime: &Arc<PersonRuntime>) -> Value {
    let model_configured = {
        let live = state.model_cfg.lock().unwrap_or_else(|p| p.into_inner());
        crate::model_configured_for(&live.model_base_url, live.api_key.is_some())
    };
    let now_ms = records::now_millis();
    let mut runs: Vec<LiveRun> = {
        let map = state.live_runs.lock().unwrap_or_else(|p| p.into_inner());
        map.values()
            .filter(|r| r.person_id == person.id)
            .cloned()
            .collect()
    };
    runs.sort_by(|a, b| a.started_ms.cmp(&b.started_ms).then_with(|| a.run_id.cmp(&b.run_id)));
    let running_pipes = pipelines::list_runs(&runtime.cfg.data_dir, Some("running"), 50);
    let pipe_by_id: std::collections::HashMap<&str, &pipelines::PipelineRun> = running_pipes
        .iter()
        .map(|pr| (pr.run_id.as_str(), pr))
        .collect();
    let mut seen_pipe_ids = std::collections::HashSet::new();
    let mut runs_json: Vec<Value> = runs
        .iter()
        .map(|run| {
            let linked_pipe = run
                .pipeline_run_id
                .as_deref()
                .and_then(|pid| {
                    seen_pipe_ids.insert(pid.to_string());
                    pipe_by_id.get(pid).copied()
                });
            let mut obj = json!({
                "active": true,
                "status": run.status,
                "run_id": run.run_id,
                "person_id": run.person_id,
                "thread_id": run.thread_id,
                "pipeline_run_id": run.pipeline_run_id,
                "step_id": run.step_id,
                "task": run.task,
                "started_ms": run.started_ms,
                "elapsed_ms": now_ms.saturating_sub(run.started_ms),
                "steps": run.steps,
            });
            if let Some(pr) = linked_pipe {
                obj["kind"] = json!(if pr.routine_id.is_some() { "routine" } else { "pipeline" });
                obj["routine_id"] = json!(pr.routine_id);
                obj["routine_name"] = json!(pr.routine_name);
            }
            obj
        })
        .collect();
    for pr in &running_pipes {
        if seen_pipe_ids.contains(&pr.run_id) {
            continue;
        }
        let steps_json: Vec<Value> = pr
            .step_states
            .iter()
            .enumerate()
            .map(|(idx, ss)| {
                let st = match ss.status.as_str() {
                    "failed" => "error",
                    "ok" | "skipped" => "done",
                    "waiting_human" => "waiting",
                    _ => "running",
                };
                json!({
                    "id": if ss.step_id.is_empty() { format!("step-{idx}") } else { ss.step_id.clone() },
                    "step_id": ss.step_id,
                    "tool": ss.kind,
                    "label": ss.label,
                    "status": st,
                    "raw": ss.label,
                    "child_items": ss.child_items().into_iter().map(|c| c.to_json()).collect::<Vec<_>>(),
                })
            })
            .collect();
        runs_json.push(json!({
            "active": true,
            "status": "running",
            "run_id": pr.run_id,
            "person_id": person.id,
            "thread_id": pr.thread_id,
            "pipeline_run_id": pr.run_id,
            "step_id": pr.steps.get(pr.current_step_index).map(|s| s.id.as_str()),
            "task": pr.routine_name,
            "started_ms": pr.created_ms,
            "elapsed_ms": now_ms.saturating_sub(pr.created_ms),
            "kind": if pr.routine_id.is_some() { "routine" } else { "pipeline" },
            "routine_id": pr.routine_id,
            "routine_name": pr.routine_name,
            "steps": steps_json,
        }));
    }
    let persisted = live_runs::list_for_person(&state.cfg.data_dir, &person.id);
    let recoverable_runs: Vec<Value> = persisted
        .iter()
        .filter(|r| r.is_recoverable())
        .map(|r| r.to_api_json(model_configured))
        .collect();
    let recent_runs: Vec<Value> = persisted
        .iter()
        .take(10)
        .map(|r| r.to_api_json(model_configured))
        .collect();
    if let Some(latest) = runs.last() {
        json!({
            "active": true,
            "status": latest.status,
            "runs": runs_json,
            "run_id": latest.run_id,
            "thread_id": latest.thread_id,
            "pipeline_run_id": latest.pipeline_run_id,
            "step_id": latest.step_id,
            "task": latest.task,
            "started_ms": latest.started_ms,
            "elapsed_ms": now_ms.saturating_sub(latest.started_ms),
            "steps": latest.steps,
            "model_configured": model_configured,
            "recoverable_runs": recoverable_runs,
            "recent_runs": recent_runs,
        })
    } else if let Some(first_pipe) = runs_json.last() {
        json!({
            "active": true,
            "status": "running",
            "runs": runs_json,
            "run_id": first_pipe["run_id"],
            "thread_id": first_pipe["thread_id"],
            "pipeline_run_id": first_pipe["pipeline_run_id"],
            "step_id": first_pipe["step_id"],
            "task": first_pipe["task"],
            "started_ms": first_pipe["started_ms"],
            "elapsed_ms": first_pipe["elapsed_ms"],
            "steps": first_pipe["steps"],
            "model_configured": model_configured,
            "recoverable_runs": recoverable_runs,
            "recent_runs": recent_runs,
        })
    } else {
        json!({
            "active": false,
            "status": if recoverable_runs.is_empty() { "idle" } else { "interrupted" },
            "runs": [],
            "run_id": "",
            "thread_id": "",
            "pipeline_run_id": Value::Null,
            "step_id": Value::Null,
            "task": "",
            "started_ms": 0,
            "elapsed_ms": 0,
            "steps": [],
            "model_configured": model_configured,
            "recoverable_runs": recoverable_runs,
            "recent_runs": recent_runs,
        })
    }
}

pub(super) enum ResumedRunResult {
    Completed(Value),
    Cancelled(Value),
    SafetyStop { thread_id: String, err: String },
    Failed { status: u16, thread_id: String, err: String },
}

/// Execute a previously claimed persisted live run (`status == "resuming"`) from
/// its saved thread and optional step snapshot. Used by both boot auto-resume
/// and `POST /api/runs/resume`.
pub(super) fn execute_resumed_run(
    state: &Arc<AppState>,
    person: &Person,
    claimed: &live_runs::PersistedLiveRun,
) -> ResumedRunResult {
    let runtime = runtime_for(state, person);
    let cfg = effective_cfg(state, &runtime);
    if !cfg.model_configured() {
        live_runs::revert_resume_claim(&state.cfg.data_dir, &claimed.person_id, &claimed.run_id, NO_KEY_ERROR);
        return ResumedRunResult::Failed {
            status: 503,
            thread_id: claimed.thread_id.clone(),
            err: NO_KEY_ERROR.to_string(),
        };
    }

    let (thread_id, history) = {
        let mut store = runtime.store.lock().unwrap();
        let tid = store.ensure_thread_preserving_id(&claimed.thread_id, &claimed.task);
        let mut hist = if claimed.snapshot.is_some() {
            Vec::new()
        } else {
            store.history_json(&tid)
        };
        if claimed.snapshot.is_none() {
            if let Some(last) = hist.last() {
                if last["role"].as_str() == Some("user")
                    && last["content"].as_str().map(str::trim) == Some(claimed.task.trim())
                {
                    hist.pop();
                }
            }
        }
        store.push(
            &tid,
            "step",
            "Picking up where I left off.",
        );
        (tid, hist)
    };

    let resume_prompt = if claimed.snapshot.is_some() {
        Some(
            "The server restarted while you were working on this task. Continue from your completed steps above and finish the task without repeating already-completed file writes."
                .to_string(),
        )
    } else {
        None
    };

    let opts = AgentLoopOptions {
        snapshot: claimed.snapshot.clone(),
        ..AgentLoopOptions::default()
    };
    let resume_opts = ResumeRunOptions {
        run_id: claimed.run_id.clone(),
        prior_steps: claimed.steps.clone(),
        prior_started_ms: claimed.started_ms,
        resume_prompt,
    };

    let ctx = ToolCtx {
        library: state.library.clone(),
        root_data_dir: state.cfg.data_dir.clone(),
        person_id: person.id.clone(),
    };

    let began = records::now_millis();
    let outcome = run_agent_resumed(
        &cfg,
        &ctx,
        &runtime.store,
        &thread_id,
        &claimed.task,
        &history,
        Some((&state.live_runs, &state.events, &person.id)),
        opts,
        resume_opts,
    );
    state.search_cache.invalidate(&person.id);

    match outcome {
        Ok(outcome) => {
            let store = runtime.store.lock().unwrap();
            let mut v = store
                .thread_json(&thread_id)
                .unwrap_or_else(|| json!({"thread_id": thread_id}));
            if let Some(prun_id) = outcome.paused_run_id {
                v["paused_pipeline_run_id"] = json!(prun_id);
            }
            if let Some(cp) = outcome.paused_checkpoint {
                v["pending_checkpoint"] = json!({
                    "prompt": cp.prompt,
                    "input_mode": cp.input_mode,
                    "choices": cp.choices,
                    "inspect_files": cp.inspect_files,
                });
            }
            v["resumed"] = json!(true);
            v["run_id"] = json!(claimed.run_id);
            v["status"] = json!("completed");
            v["written_files"] = json!(outcome.written_files);
            v["usage"] = outcome.usage.to_json();
            v["engagement_id"] = json!(outcome.engagement_id);
            if outcome.budget_gated {
                v["budget_gated"] = json!(true);
                v["decision_id"] = json!(outcome.decision_id);
            }
            ResumedRunResult::Completed(v)
        }
        Err(e) if e == "run cancelled by user" => {
            let mut store = runtime.store.lock().unwrap();
            store.note_stopped(&thread_id, began);
            let mut v = store
                .thread_json(&thread_id)
                .unwrap_or_else(|| json!({"thread_id": thread_id}));
            v["resumed"] = json!(true);
            v["run_id"] = json!(claimed.run_id);
            v["cancelled"] = json!(true);
            v["status"] = json!("cancelled");
            ResumedRunResult::Cancelled(v)
        }
        Err(e) if e.starts_with(tripwire::HALT_PREFIX) => ResumedRunResult::SafetyStop {
            thread_id,
            err: e,
        },
        Err(e) => {
            runtime.store.lock().unwrap().push(&thread_id, "error", &e);
            ResumedRunResult::Failed {
                status: 500,
                thread_id,
                err: e,
            }
        }
    }
}

/// Routes live run status/SSE/cancel/resume, pipelines, apps execution, threads, and chat.
pub(super) fn try_route_runs_and_chat(
    stream: &mut ConnStream,
    state: &Arc<AppState>,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    ctx: &ToolCtx,
) -> Option<std::io::Result<()>> {
    let root_cfg = &state.cfg;
    let _ = root_cfg;
    Some(match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/api/pipelines/validate") => {
            if state.gate_token.is_none()
                && !host_allowed(req.host.as_deref().unwrap_or(""), &state.allowed_hosts)
            {
                return Some(respond_err(stream, 403, "loopback host required"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
                }
            };
            let (status, payload) =
                pipelines::validate_pipeline_payload(&runtime.cfg, &state.library, &parsed);
            respond_json(stream, status, &payload)
        }
        ("POST", "/api/pipelines/run") => {
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
                }
            };
            let env = pipeline_exec_env(state, person, runtime, ctx);
            match pipelines::create_and_start_pipeline(env, &parsed, true) {
                Ok(run) => respond_json(stream, 202, &json!({ "run": run.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/pipelines/runs") => {
            let status_filter = query_param(&req.query, "status");
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 200);
            let runs = pipelines::list_runs(&runtime.cfg.data_dir, status_filter.as_deref(), limit);
            let items: Vec<Value> = runs.into_iter().map(|r| r.to_json()).collect();
            respond_json(stream, 200, &json!({ "runs": items }))
        }
        ("GET", path) if path.starts_with("/api/pipelines/runs/") => {
            let raw_id = path.trim_start_matches("/api/pipelines/runs/").trim();
            let run_id = percent_decode(raw_id).trim().to_string();
            if run_id.is_empty() || run_id.contains('/') || run_id.contains("..") {
                return Some(respond_err(stream, 400, "invalid pipeline run id"));
            }
            match pipelines::get_run(&runtime.cfg.data_dir, &run_id) {
                Some(run) => respond_json(stream, 200, &json!({ "run": run.to_json() })),
                None => respond_err(stream, 404, "pipeline run not found"),
            }
        }
        ("POST", path) if path.starts_with("/api/pipelines/runs/") && path.ends_with("/resume") => {
            let raw_id = path
                .strip_prefix("/api/pipelines/runs/")
                .and_then(|r| r.strip_suffix("/resume"))
                .unwrap_or("")
                .trim();
            let run_id = percent_decode(raw_id).trim().to_string();
            if run_id.is_empty() || run_id.contains('/') || run_id.contains("..") {
                return Some(respond_err(stream, 400, "invalid pipeline run id"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
                }
            };
            let env = pipeline_exec_env(state, person, runtime, ctx);
            match pipelines::resume_pipeline(env, &run_id, &parsed, true) {
                Ok(run) => respond_json(stream, 202, &json!({ "run": run.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", path) if path.starts_with("/api/pipelines/runs/") && path.ends_with("/retry") => {
            let raw_id = path
                .strip_prefix("/api/pipelines/runs/")
                .and_then(|r| r.strip_suffix("/retry"))
                .unwrap_or("")
                .trim();
            let run_id = percent_decode(raw_id).trim().to_string();
            if run_id.is_empty() || run_id.contains('/') || run_id.contains("..") {
                return Some(respond_err(stream, 400, "invalid pipeline run id"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
                }
            };
            let from_step_index = parsed.get("from_step_index").and_then(|v| v.as_u64()).map(|n| n as usize);
            let env = pipeline_exec_env(state, person, runtime, ctx);
            match pipelines::retry_pipeline(env, &run_id, from_step_index, true) {
                Ok(run) => respond_json(stream, 202, &json!({ "run": run.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", path) if path.starts_with("/api/pipelines/runs/") && path.ends_with("/cancel") => {
            let raw_id = path
                .strip_prefix("/api/pipelines/runs/")
                .and_then(|r| r.strip_suffix("/cancel"))
                .unwrap_or("")
                .trim();
            let run_id = percent_decode(raw_id).trim().to_string();
            if run_id.is_empty() || run_id.contains('/') || run_id.contains("..") {
                return Some(respond_err(stream, 400, "invalid pipeline run id"));
            }
            let env = pipeline_exec_env(state, person, runtime, ctx);
            match pipelines::cancel_pipeline(&env, &run_id) {
                Ok(run) => respond_json(stream, 200, &json!({ "run": run.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/runs/status") => {
            respond_json(stream, 200, &runs_status_json(state, person, runtime))
        }
        ("GET", "/api/runs/stream") => {
            let thread_filter = query_param(&req.query, "thread_id");
            let once = query_param(&req.query, "once")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            let requested_since = query_param(&req.query, "since")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .or_else(|| {
                    req.last_event_id
                        .as_deref()
                        .and_then(|s| s.trim().parse::<u64>().ok())
                });
            // A held stream lasts as long as its window; `once` is an ordinary request.
            let _place = if once {
                None
            } else {
                match live::take(format!("person:{}", person.id)) {
                    Ok(place) => place,
                    Err((status, msg)) => return Some(respond_err(stream, status, msg)),
                }
            };
            // Capture cursor BEFORE snapshotting run state and BEFORE writing any
            // bytes to the socket so no event published concurrently is ever skipped.
            // An id from before a restart is ahead of the new counter; waiting
            // for it would silence the stream, so start from now instead.
            let head = state.events.head_seq();
            let cursor = requested_since.filter(|s| *s <= head).unwrap_or(head);
            let initial = runs_status_json(state, person, runtime);
            sse::stream_sse_from(
                stream,
                &state.events,
                &person.id,
                thread_filter.as_deref(),
                &initial,
                cursor,
                once,
            )
        }
        ("POST", "/api/runs/resume")
        | ("POST", _) if req.path == "/api/runs/resume" || (req.path.starts_with("/api/runs/") && req.path.ends_with("/resume")) => {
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
            let path_run_id = if req.path != "/api/runs/resume" {
                req.path
                    .strip_prefix("/api/runs/")
                    .and_then(|r| r.strip_suffix("/resume"))
                    .map(|s| percent_decode(s).trim().to_string())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            let body_run_id = parsed["run_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let target_run_id = path_run_id.or(body_run_id);
            let target_thread_id = parsed["thread_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let allow_failed = parsed["allow_failed"].as_bool().unwrap_or(false);
            let async_mode = parsed["async"].as_bool().unwrap_or(false);

            let eff = effective_cfg(state, runtime);
            if !eff.model_configured() {
                let candidate = {
                    let all = live_runs::list_for_person(&state.cfg.data_dir, &person.id);
                    if let Some(ref rid) = target_run_id {
                        all.into_iter().find(|r| r.run_id == *rid)
                    } else {
                        all.into_iter().find(|r| {
                            r.is_recoverable()
                                && target_thread_id
                                    .as_deref()
                                    .map(|t| r.thread_id == t)
                                    .unwrap_or(true)
                        })
                    }
                };
                return Some(match candidate {
                    Some(run) => respond_json(
                        stream,
                        503,
                        &json!({
                            "error": NO_KEY_ERROR,
                            "run_id": run.run_id,
                            "thread_id": run.thread_id,
                            "status": run.status,
                        }),
                    ),
                    None => respond_err(stream, 404, "no interrupted run available to resume"),
                });
            }

            let busy_now = state
                .live_runs
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .values()
                .any(|r| r.person_id == person.id && r.pipeline_run_id.is_none());
            if busy_now {
                return Some(respond_err(
                    stream,
                    409,
                    "another run is already active for this person",
                ));
            }

            let claimed = match live_runs::claim_for_resume(
                &state.cfg.data_dir,
                &person.id,
                target_run_id.as_deref(),
                target_thread_id.as_deref(),
                allow_failed,
            ) {
                Ok(c) => c,
                Err((status, msg)) => return Some(respond_err(stream, status, &msg)),
            };

            if async_mode {
                let st_bg = state.clone();
                let person_bg = person.clone();
                let claimed_bg = claimed.clone();
                let _ = std::thread::Builder::new()
                    .name("ergon-resume".to_string())
                    .stack_size(2 * 1024 * 1024)
                    .spawn(move || {
                        let _ = execute_resumed_run(&st_bg, &person_bg, &claimed_bg);
                    });
                return Some(respond_json(
                    stream,
                    202,
                    &json!({
                        "resuming": true,
                        "run_id": claimed.run_id,
                        "thread_id": claimed.thread_id,
                        "status": "resuming",
                        "prior_steps": claimed.steps.len(),
                    }),
                ));
            }

            match execute_resumed_run(state, person, &claimed) {
                ResumedRunResult::Completed(v) | ResumedRunResult::Cancelled(v) => {
                    respond_json(stream, 200, &v)
                }
                ResumedRunResult::SafetyStop { thread_id, err } => {
                    respond_safety_stop(stream, runtime, &thread_id, &err)
                }
                ResumedRunResult::Failed {
                    status,
                    thread_id,
                    err,
                } => respond_json(
                    stream,
                    status,
                    &json!({
                        "error": err,
                        "run_id": claimed.run_id,
                        "thread_id": thread_id,
                        "status": if status == 503 { "interrupted" } else { "failed" },
                    }),
                ),
            }
        }
        ("POST", path) if path.starts_with("/api/runs/") && path.ends_with("/cancel") => {
            let raw_id = path
                .strip_prefix("/api/runs/")
                .and_then(|r| r.strip_suffix("/cancel"))
                .unwrap_or("")
                .trim();
            let id = percent_decode(raw_id).trim().to_string();
            let matched: Vec<(String, String)> = {
                let map = state.live_runs.lock().unwrap();
                let mut list: Vec<(u64, String, String)> = map
                    .values()
                    .filter(|run| {
                        run.person_id == person.id
                            && (id == "active"
                                || id.is_empty()
                                || run.run_id == id
                                || run.thread_id == id
                                || run.pipeline_run_id.as_deref() == Some(id.as_str()))
                    })
                    .map(|run| {
                        run.cancel.store(true, Ordering::SeqCst);
                        (run.started_ms, run.run_id.clone(), run.thread_id.clone())
                    })
                    .collect();
                list.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                list.into_iter().map(|(_, rid, tid)| (rid, tid)).collect()
            };
            // A stopped task's questions stop asking: nobody is waiting on the answer any more.
            for (_, thread) in &matched {
                for d in records::load_decisions(&runtime.cfg.data_dir) {
                    if d["status"] == "pending" && d["thread_id"] == thread.as_str() && matches!(d["kind"].as_str(), Some("question" | "checkpoint")) {
                        records::expire_decision(&runtime.cfg.data_dir, d["id"].as_str().unwrap_or(""), "Stopped before you answered.");
                    }
                }
            }
            // Stopping a run mid-way says the work was heading the wrong way.
            for (_, thread) in &matched {
                improve::signal_in(&root_cfg.data_dir, "retry", "chat", &person.id);
                let asked = runtime.store.lock().unwrap().thread_json(thread).and_then(|t| t["messages"].as_array().and_then(|m| m.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str().map(str::to_string))));
                improve::mistakes::note_in(&root_cfg.data_dir, "stop", "chat", &asked.unwrap_or_default(), &[]);
            }
            let mut candidate_pipes = pipelines::list_runs(&runtime.cfg.data_dir, Some("running"), 50);
            if id != "active" && !id.is_empty() {
                candidate_pipes.extend(pipelines::list_runs(&runtime.cfg.data_dir, Some("paused_checkpoint"), 50));
                candidate_pipes.extend(pipelines::list_runs(&runtime.cfg.data_dir, Some("interrupted"), 50));
            }
            let matching_pipes: Vec<(String, String)> = candidate_pipes
                .into_iter()
                .filter(|pr| {
                    id == "active"
                        || id.is_empty()
                        || pr.run_id == id
                        || (!pr.thread_id.is_empty() && pr.thread_id == id)
                })
                .map(|pr| (pr.run_id, pr.thread_id))
                .collect();
            if !matching_pipes.is_empty() {
                let env = pipeline_exec_env(state, person, runtime, ctx);
                for (pr_id, _) in &matching_pipes {
                    let _ = pipelines::cancel_pipeline(&env, pr_id);
                }
            }
            if matched.is_empty() && matching_pipes.is_empty() {
                respond_err(stream, 404, "no matching active run")
            } else {
                // A program the run started on their own computer ends too.
                let who = person.id.clone();
                let root = state.cfg.data_dir.clone();
                std::thread::spawn(move || crate::desktop_control::stop_pc_work(&root, &who));
                let ts_ms = records::now_millis();
                let mut cancelled_run_ids = Vec::with_capacity(matched.len() + matching_pipes.len());
                for (run_id, thread_id) in &matched {
                    cancelled_run_ids.push(run_id.clone());
                    state.events.publish(
                        "run_cancelling",
                        &person.id,
                        run_id,
                        thread_id,
                        json!({"ts_ms": ts_ms}),
                    );
                }
                for (pr_id, _) in &matching_pipes {
                    if !cancelled_run_ids.contains(pr_id) {
                        cancelled_run_ids.push(pr_id.clone());
                    }
                }
                let (first_run_id, first_thread_id) = matched
                    .first()
                    .or_else(|| matching_pipes.first())
                    .expect("non-empty matched or matching_pipes");
                respond_json(
                    stream,
                    200,
                    &json!({
                        "cancelled": true,
                        "run_id": first_run_id,
                        "thread_id": first_thread_id,
                        "cancelled_run_ids": cancelled_run_ids,
                    }),
                )
            }
        }
        ("POST", path) if path.starts_with("/api/apps/") && path.ends_with("/run") => {
            // Single strip, not trim_*_matches (which strips
            // repeatedly and would resolve "/api/apps/foo/run/run"
            // to the app "foo").
            let id = path
                .strip_prefix("/api/apps/")
                .and_then(|rest| rest.strip_suffix("/run"))
                .unwrap_or("")
                .to_string();
            let item = {
                let lib = state.library.lock().unwrap();
                lib.get(&id)
            };
            let Some(item) = item else {
                return Some(respond_err(stream, 404, "app not found"));
            };
            if item.kind != "app" {
                return Some(respond_err(stream, 400, "that library item is not an app"));
            }
            let suite = library::load_suite(&runtime.cfg.data_dir);
            if !suite.installed.contains(&item.id) {
                return Some(respond_err(stream, 400, "that app is not in this person's suite"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            // Every field the template actually uses must be filled
            // BEFORE substitution — checking afterwards cannot work:
            // substitution erases the evidence of an empty field and
            // the run would start with a hole in its instructions.
            for field in &item.fields {
                if item.template.contains(&format!("{{{field}}}")) {
                    let value = parsed["fields"][field.as_str()]
                        .as_str()
                        .unwrap_or("")
                        .trim();
                    if value.is_empty() {
                        return Some(respond_err(stream, 400, "fill in every field before running the app"));
                    }
                }
            }
            // Fill the template's {field} slots from the run's inputs.
            let mut task = item.template.clone();
            for field in &item.fields {
                let value = parsed["fields"][field.as_str()]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                task = task.replace(&format!("{{{field}}}"), &value);
            }
            let cfg = effective_cfg(state, runtime);
            let thread_id = {
                let mut store = runtime.store.lock().unwrap();
                let tid = store.create_thread();
                store.push(&tid, "user", &format!("{} — {}", item.name, task));
                tid
            };
            if !cfg.model_configured() {
                runtime
                    .store
                    .lock()
                    .unwrap()
                    .push(&thread_id, "error", NO_KEY_ERROR);
                return Some(respond_json(
                    stream,
                    503,
                    &json!({"error": NO_KEY_ERROR, "thread_id": thread_id}),
                ));
            }
            let outcome = run_agent_live(
                &cfg,
                ctx,
                &runtime.store,
                &thread_id,
                &task,
                &[],
                Some((&state.live_runs, &state.events, &person.id)),
            );
            state.search_cache.invalidate(&person.id);
            match outcome {
                Ok(outcome) => {
                    let store = runtime.store.lock().unwrap();
                    let mut v = store
                        .thread_json(&thread_id)
                        .unwrap_or_else(|| json!({"thread_id": thread_id}));
                    if let Some(prun_id) = outcome.paused_run_id {
                        v["paused_pipeline_run_id"] = json!(prun_id);
                    }
                    if let Some(cp) = outcome.paused_checkpoint {
                        v["pending_checkpoint"] = json!({
                            "prompt": cp.prompt,
                            "input_mode": cp.input_mode,
                            "choices": cp.choices,
                            "inspect_files": cp.inspect_files,
                        });
                    }
                    v["usage"] = outcome.usage.to_json();
                    v["engagement_id"] = json!(outcome.engagement_id);
                    if outcome.budget_gated {
                        v["budget_gated"] = json!(true);
                        v["decision_id"] = json!(outcome.decision_id);
                    }
                    if let Some(qb) = outcome.quality_bar {
                        v["quality_bar"] = qb;
                    }
                    respond_json(stream, 200, &v)
                }
                Err(e) if e.starts_with(tripwire::HALT_PREFIX) => {
                    respond_safety_stop(stream, runtime, &thread_id, &e)
                }
                Err(e) => {
                    runtime.store.lock().unwrap().push(&thread_id, "error", &e);
                    respond_json(stream, 500, &json!({"error": e, "thread_id": thread_id}))
                }
            }
        }
        ("GET", "/api/threads") => {
            let mut store = runtime.store.lock().unwrap();
            store.reload();
            respond_json(stream, 200, &store.list_json())
        }
        ("GET", "/api/sessions/overview") => {
            let mut store = runtime.store.lock().unwrap();
            store.reload();
            store.ensure_main_session();
            let main_session = store
                .threads
                .iter()
                .find(|t| t.id == "main")
                .map(crate::thread_summary_json)
                .unwrap_or_else(|| json!({ "id": "main", "kind": "main", "title": "Main Teammate" }));
            let sub_sessions: Vec<Value> = store
                .threads
                .iter()
                .filter(|t| t.id != "main")
                .rev()
                .map(crate::thread_summary_json)
                .collect();
            let (_, board_msgs) = session_manager::read_board_since(&runtime.cfg.data_dir, 0, 50);
            let board_messages: Vec<Value> = board_msgs.iter().map(|m| m.to_json()).collect();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "main_session": main_session,
                    "sub_sessions": sub_sessions,
                    "board_messages": board_messages,
                }),
            )
        }
        ("POST", "/api/sessions/sub") => {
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
            match session_manager::spawn_sub_session(&runtime.cfg, &parsed) {
                Ok(v) => {
                    runtime.store.lock().unwrap().reload();
                    respond_json(stream, 201, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/sessions/board") => {
            let since = query_param(&req.query, "since")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let limit = query_param(&req.query, "limit")
                .and_then(|s| s.trim().parse::<usize>().ok())
                .unwrap_or(50);
            let (head, msgs) = session_manager::read_board_since(&runtime.cfg.data_dir, since, limit);
            let messages: Vec<Value> = msgs.iter().map(|m| m.to_json()).collect();
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "head": head,
                    "messages": messages,
                }),
            )
        }
        ("POST", "/api/sessions/board") => {
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let from = parsed["from_session"].as_str().unwrap_or("main");
            let to = parsed["to_session"].as_str().unwrap_or("main");
            let rank = parsed["rank"].as_str();
            let tag = parsed["tag"].as_str().unwrap_or("update");
            let text = parsed["text"]
                .as_str()
                .or_else(|| parsed["message"].as_str())
                .unwrap_or("");
            match session_manager::post_board_message(
                &runtime.cfg.data_dir,
                from,
                to,
                rank,
                tag,
                text,
            ) {
                Ok(msg) => respond_json(
                    stream,
                    201,
                    &json!({ "ok": true, "message": msg.to_json() }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/threads") => {
            let mut store = runtime.store.lock().unwrap();
            let id = store.create_thread();
            let v = store.thread_json(&id).unwrap_or_else(|| json!({"id": id}));
            respond_json(stream, 201, &v)
        }
        ("POST", "/api/chat") => {
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                Value::Null
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => {
                        return Some(respond_err(stream, 400, "request body is not valid JSON"))}
                }
            };
            let message = parsed["message"].as_str().unwrap_or("").trim().to_string();
            if message.is_empty() {
                return Some(respond_err(stream, 400, "message is required"));
            }
            // Files attached in the composer are already in the workspace; name them so the agent knows.
            let attached: Vec<&str> = parsed["attachments"].as_array().map(|a| a.iter().filter_map(Value::as_str).take(20).collect()).unwrap_or_default();
            let message = if attached.is_empty() { message } else { format!("{message}\n\n(Attached files: {})", attached.join(", ")) };
            let cfg = effective_cfg(state, runtime);
            let role = crate::auth::resolve_person_role(&state.cfg.data_dir, &person.id);
            let message = match crate::import::bring_in_note(&cfg, &state.cfg.data_dir, role, &person.id, &message) {
                Some(note) => format!("{message}\n\n{note}"),
                None => message,
            };
            // A browser sends a cut-off request again by itself: after a restart the first copy is already being resumed.
            // shortcut: a resend that lands after that run has finished still runs again; give each send an id if that is seen.
            let asked_in = parsed["thread_id"].as_str().unwrap_or("");
            let resuming = |r: &live_runs::PersistedLiveRun| r.status == "resuming" && r.person_id == person.id && r.task == message && (asked_in.is_empty() || r.thread_id == asked_in);
            if let Some(run) = live_runs::list_for_person(&state.cfg.data_dir, &person.id).into_iter().find(resuming) {
                return Some(respond_json(stream, 202, &json!({"ok": true, "run_id": run.run_id, "thread_id": run.thread_id, "queued": true})));
            }
            // The user's words are recorded FIRST, before any failure
            // path: a refused or failed run must never silently lose
            // the task the person typed (the no-key path used to drop
            // it, so the message vanished on reload).
            let by_person = from_a_person(req);
            if let Some(minutes) = parsed["utc_offset_minutes"].as_i64() {
                records::note_person_offset(&runtime.cfg.data_dir, minutes);
            }
            if by_person {
                crate::improve::note_request(&state.cfg, &person.id, &message);
            }
            // A tracked goal runs in a thread of its own, so the person keeps chatting meanwhile.
            let goal_id = parsed["goal_id"].as_str().map(str::to_string);
            let (thread_id, history, asked) = {
                let mut store = runtime.store.lock().unwrap();
                let requested = if goal_id.is_some() { "" } else { parsed["thread_id"].as_str().unwrap_or("") };
                // A named thread must exist: opening a new one silently
                // would put the message somewhere the person never asked (EB3).
                if !requested.is_empty() && store.thread_json(requested).is_none() {
                    return Some(respond_err(stream, 404, "no such thread"));
                }
                let tid = store.ensure_thread(requested);
                let history = store.history_json(&tid);
                if by_person {
                    store.push_typed(&tid, &message);
                } else {
                    store.push(&tid, "user", &message);
                }
                let asked = by_person.then(|| store.typed_words(&tid));
                (tid, history, asked)
            };
            if !cfg.model_configured() {
                runtime
                    .store
                    .lock()
                    .unwrap()
                    .push(&thread_id, "error", NO_KEY_ERROR);
                return Some(respond_json(
                    stream,
                    503,
                    &json!({"error": NO_KEY_ERROR, "thread_id": thread_id}),
                ));
            }
            if let Some(gid) = &goal_id {
                if let Err(e) = crate::goal_loops::set_goal_thread(&runtime.cfg.data_dir, gid, &thread_id) {
                    return Some(respond_err(stream, 404, &e));
                }
            }
            let async_mode = goal_id.is_some() || parsed["async"].as_bool().unwrap_or(false);
            if async_mode {
                let run_id = format!(
                    "run-{}-{}",
                    records::now_millis(),
                    ASYNC_CHAT_SEQ.fetch_add(1, Ordering::SeqCst)
                );
                let st_bg = state.clone();
                let person_bg = person.clone();
                let rt_bg = runtime.clone();
                let ctx_bg = ctx.clone();
                let tid_bg = thread_id.clone();
                // The goal's rules ride with the request, where the model reads them first.
                let msg_bg = match &goal_id {
                    Some(gid) => format!("{message}\n\n(Tracked goal {gid}, running in the background. Plan only if it needs one. Report each real milestone with goal_progress, and start helpers with swarm add for parts that can run side by side. Finish with goal_progress done:true.)"),
                    None => message.clone(),
                };
                let hist_bg = history.clone();
                let rid_bg = run_id.clone();
                let goal_bg = goal_id.clone();
                let goal_stop = goal_id.clone();
                let _ = std::thread::Builder::new()
                    .name("ergon-chat-run".to_string())
                    .stack_size(2 * 1024 * 1024)
                    .spawn(move || {
                        let opts = AgentLoopOptions {
                            preassigned_run_id: Some(rid_bg),
                            asked,
                            goal_id: goal_bg,
                            ..AgentLoopOptions::default()
                        };
                        let began = records::now_millis();
                        let res = run_agent_with_options(
                            &cfg,
                            &ctx_bg,
                            &rt_bg.store,
                            &tid_bg,
                            &msg_bg,
                            &hist_bg,
                            Some((&st_bg.live_runs, &st_bg.events, &person_bg.id)),
                            opts,
                        );
                        st_bg.search_cache.invalidate(&person_bg.id);
                        match res {
                            Ok(outcome) => {
                                if let (Some(gid), None) = (&goal_stop, &outcome.paused_checkpoint) {
                                    finish_goal(&rt_bg.cfg.data_dir, &rt_bg.store, gid, &outcome.summary, &outcome.written_files);
                                }
                            }
                            Err(e) if e == "run cancelled by user" => {
                                rt_bg.store.lock().unwrap().note_stopped(&tid_bg, began);
                            }
                            Err(e) => {
                                rt_bg.store.lock().unwrap().push(&tid_bg, "error", &e);
                                if let Some(gid) = &goal_stop {
                                    fail_goal(&rt_bg.cfg.data_dir, &rt_bg.store, gid, &e);
                                }
                            }
                        }
                    });
                return Some(respond_json(
                    stream,
                    202,
                    &json!({
                        "ok": true,
                        "run_id": run_id,
                        "thread_id": thread_id,
                        "queued": true,
                    }),
                ));
            }
            let began = records::now_millis();
            let outcome = run_agent_with_options(
                &cfg,
                ctx,
                &runtime.store,
                &thread_id,
                &message,
                &history,
                Some((&state.live_runs, &state.events, &person.id)),
                AgentLoopOptions {
                    asked,
                    ..AgentLoopOptions::default()
                },
            );
            state.search_cache.invalidate(&person.id);
            match outcome {
                Ok(outcome) => {
                    let store = runtime.store.lock().unwrap();
                    let mut v = store
                        .thread_json(&thread_id)
                        .unwrap_or_else(|| json!({"thread_id": thread_id}));
                    if let Some(prun_id) = outcome.paused_run_id {
                        v["paused_pipeline_run_id"] = json!(prun_id);
                    }
                    if let Some(cp) = outcome.paused_checkpoint {
                        v["pending_checkpoint"] = json!({
                            "prompt": cp.prompt,
                            "input_mode": cp.input_mode,
                            "choices": cp.choices,
                            "inspect_files": cp.inspect_files,
                        });
                    }
                    v["usage"] = outcome.usage.to_json();
                    v["engagement_id"] = json!(outcome.engagement_id);
                    if outcome.budget_gated {
                        v["budget_gated"] = json!(true);
                        v["decision_id"] = json!(outcome.decision_id);
                    }
                    if let Some(qb) = outcome.quality_bar {
                        v["quality_bar"] = qb;
                    }
                    respond_json(stream, 200, &v)
                }
                Err(e) if e == "run cancelled by user" => {
                    let mut store = runtime.store.lock().unwrap();
                    store.note_stopped(&thread_id, began);
                    let mut v = store
                        .thread_json(&thread_id)
                        .unwrap_or_else(|| json!({"thread_id": thread_id}));
                    v["cancelled"] = json!(true);
                    respond_json(stream, 200, &v)
                }
                Err(e) if e.starts_with(tripwire::HALT_PREFIX) => {
                    respond_safety_stop(stream, runtime, &thread_id, &e)
                }
                Err(e) => {
                    runtime.store.lock().unwrap().push(&thread_id, "error", &e);
                    respond_json(stream, 500, &json!({"error": e, "thread_id": thread_id}))
                }
            }
        }
        ("GET", "/api/voice/status") => {
            let mut v = state.voice.status_json();
            v["can_manage"] = json!(auth::manages_company(&state.cfg.data_dir, &person.id));
            v["person_id"] = json!(person.id);
            v["person_name"] = json!(person.name);
            v["supports_browser_speech"] = json!(true);
            respond_json(stream, 200, &v)
        }
        ("GET", "/api/voice/config") => {
            let mut v = state.voice.status_json();
            v["can_manage"] = json!(auth::manages_company(&state.cfg.data_dir, &person.id));
            v["enabled"] = json!(true);
            v["person_id"] = json!(person.id);
            v["person_name"] = json!(person.name);
            v["default_voice"] = json!("calm");
            v["supports_browser_speech"] = json!(true);
            respond_json(stream, 200, &v)
        }
        ("POST", "/api/voice/install") => {
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                Value::Null
            } else {
                serde_json::from_slice(&req.body).unwrap_or(Value::Null)
            };
            let profile = parsed["profile"].as_str();
            let v = state.voice.start_install(profile);
            respond_json(stream, 202, &v)
        }
        ("POST", "/api/voice/install/cancel") => {
            let v = state.voice.cancel_install();
            respond_json(stream, 200, &v)
        }
        ("POST", "/api/voice/uninstall") => match state.voice.uninstall() {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 500, &e),
        },
        ("POST", "/api/voice/settings") => {
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match state.voice.update_settings(&parsed) {
                Ok(settings) => respond_json(stream, 200, &json!({ "ok": true, "settings": settings })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/voice/turn-check") => {
            if req.body.is_empty() || req.body.len() > 4 * 1024 * 1024 {
                return Some(respond_err(stream, 400, "WAV audio body (up to 4 MB) is required"));
            }
            match state.voice.turn_check(&req.body) {
                Ok(v) => respond_json(stream, 200, &v),
                Err(e) => respond_json(stream, 503, &json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/voice/stt") => {
            if req.body.is_empty() || req.body.len() > 16 * 1024 * 1024 {
                return Some(respond_err(stream, 400, "WAV audio body (up to 16 MB) is required"));
            }
            match state.voice.transcribe(&req.body) {
                Ok(mut v) => {
                    // Names the speech model has never heard are snapped back to the company's own word list.
                    let heard = v["text"].as_str().unwrap_or("").to_string();
                    let terms = crate::voice_vocab::terms(&state.cfg, &state.people.read().unwrap());
                    let said = crate::voice_vocab::apply_learned(&heard, &crate::voice_vocab::learned(&state.cfg.data_dir));
                    let fixed = crate::voice_vocab::correct(&said, &terms);
                    if fixed != heard {
                        v["raw_text"] = json!(heard);
                        v["text"] = json!(fixed);
                    }
                    respond_json(stream, 200, &v)
                }
                Err(e) => respond_json(stream, 503, &json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/voice/tts") => {
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let raw_text = parsed["text"].as_str().unwrap_or("");
            let spoken = strip_markdown_for_speech(raw_text);
            if spoken.trim().is_empty() {
                return Some(respond_err(stream, 400, "text is required"));
            }
            let current = state.voice.status_json();
            let voice = parsed["voice"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| current["settings"]["voice"].as_str().unwrap_or("af_heart"))
                .to_string();
            let speed = parsed["speed"]
                .as_f64()
                .unwrap_or_else(|| current["settings"]["speed"].as_f64().unwrap_or(1.0));
            let tts_req = json!({
                "text": spoken,
                "voice": voice,
                "speed": speed,
                "engine": parsed["engine"],
                "instruct": parsed["instruct"],
            });
            match state.voice.synthesize(&tts_req) {
                Ok((wav, headers)) => {
                    let mut extra = Vec::new();
                    if let Some(eng) = headers.get("x-voice-engine") {
                        extra.push(("X-Voice-Engine", eng.clone()));
                    }
                    if let Some(lat) = headers.get("x-voice-latency-ms") {
                        extra.push(("X-Voice-Latency-Ms", lat.clone()));
                    }
                    respond_bytes(stream, 200, "audio/wav", &wav, &extra)
                }
                Err(e) => respond_json(stream, 503, &json!({ "ok": false, "error": e })),
            }
        }
        ("POST", "/api/voice/turn") => {
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                Value::Null
            } else {
                match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(_) => {
                        return Some(respond_err(stream, 400, "request body is not valid JSON"))
                    }
                }
            };
            let transcript = parsed["transcript"].as_str().unwrap_or("").trim().to_string();
            if transcript.is_empty() {
                return Some(respond_err(stream, 400, "transcript is required"));
            }
            let cfg = effective_cfg(state, runtime);
            let by_person = from_a_person(req);
            let (thread_id, history, asked) = {
                let mut store = runtime.store.lock().unwrap();
                let requested = parsed["thread_id"].as_str().unwrap_or("");
                if !requested.is_empty() && store.thread_json(requested).is_none() {
                    return Some(respond_err(stream, 404, "no such thread"));
                }
                let tid = store.ensure_thread(requested);
                let history = store.history_json(&tid);
                if by_person {
                    store.push_typed(&tid, &transcript);
                } else {
                    store.push(&tid, "user", &transcript);
                }
                let asked = by_person.then(|| store.typed_words(&tid));
                (tid, history, asked)
            };

            if !cfg.model_configured() {
                let wf_count =
                    crate::cli_anything::list_recorded_workflows(&runtime.cfg.data_dir).len();
                let node_count = crate::desktop_control::list_nodes_for(
                    &state.cfg.data_dir,
                    &person.id,
                    false,
                )
                .len();
                let reply_text = format!(
                    "Got it, {}. I noted your request: \"{}\". I am ready to help with your workspace ({} saved workflows, {} paired computers).",
                    if person.name.trim().is_empty() { "there" } else { person.name.trim() },
                    truncate(&transcript, 140),
                    wf_count,
                    node_count
                );
                let spoken_text = strip_markdown_for_speech(&reply_text);
                runtime
                    .store
                    .lock()
                    .unwrap()
                    .push(&thread_id, "assistant", &reply_text);
                return Some(respond_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "thread_id": thread_id,
                        "reply_text": reply_text,
                        "spoken_text": spoken_text,
                        "steps": ["Recorded voice turn in conversation thread"],
                        "actions_taken": [],
                    }),
                ));
            }

            let outcome = run_agent_with_options(
                &cfg,
                ctx,
                &runtime.store,
                &thread_id,
                &transcript,
                &history,
                Some((&state.live_runs, &state.events, &person.id)),
                AgentLoopOptions {
                    asked,
                    ..AgentLoopOptions::default()
                },
            );
            state.search_cache.invalidate(&person.id);
            match outcome {
                Ok(outcome) => {
                    let reply_text = outcome.summary.replace("Rune", "workflow");
                    let spoken_text = strip_markdown_for_speech(&reply_text);
                    let mut actions_taken = outcome.written_files.clone();
                    for s in &outcome.steps {
                        if !actions_taken.contains(s) {
                            actions_taken.push(s.clone());
                        }
                    }
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "thread_id": thread_id,
                            "reply_text": reply_text,
                            "spoken_text": spoken_text,
                            "steps": outcome.steps,
                            "actions_taken": actions_taken,
                        }),
                    )
                }
                Err(e) if e.starts_with(tripwire::HALT_PREFIX) => {
                    respond_safety_stop(stream, runtime, &thread_id, &e)
                }
                Err(e) => {
                    runtime.store.lock().unwrap().push(&thread_id, "error", &e);
                    respond_json(stream, 500, &json!({"error": e, "thread_id": thread_id}))
                }
            }
        }
        ("GET", "/api/session/bootstrap") => {
            let is_manager = cfg!(feature = "management")
                && (std::env::var("ERGON_MODE").ok().as_deref() == Some("manager")
                    || desktop_control::is_caller_admin(&state.cfg.data_dir, &person.id));
            let mode = if is_manager { "manager" } else { "employee" };
            let identity = crate::agent_identity::load_or_init(&runtime.cfg.data_dir, &person.id);
            let (mut main_thread, tasks) = {
                let mut store = runtime.store.lock().unwrap();
                store.reload();
                store.ensure_main_session();
                if let Some(cur_title) = store
                    .threads
                    .iter()
                    .find(|t| t.id == "main")
                    .map(|t| t.title.clone())
                {
                    if cur_title.trim().is_empty()
                        || cur_title == "Main Teammate"
                        || cur_title.eq_ignore_ascii_case("Ergon")
                    {
                        store.set_main_title(&identity.name);
                    }
                }
                let main_thread = store
                    .thread_json("main")
                    .unwrap_or_else(|| json!({ "id": "main", "kind": "main", "messages": [] }));
                let tasks = store.list_json()["threads"].clone();
                (main_thread, tasks)
            };
            show_settled_cards(&mut main_thread, &runtime.cfg.data_dir);
            let idx = person_idx(state, person, runtime);
            let (_, files) = idx.list_files_scoped(0, Some(50), "", None, None);
            let active_swarm = std::fs::read_to_string(runtime.cfg.data_dir.join("swarms.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| {
                    v["swarms"].as_array().and_then(|arr| {
                        arr.iter()
                            .rev()
                            .find(|sw| matches!(sw["status"].as_str(), Some("running" | "active" | "waiting")))
                            .or_else(|| arr.last())
                            .cloned()
                    })
                })
                .unwrap_or(Value::Null);
            let harness_summary = harness_steward::status_summary_json(
                &state.cfg.data_dir,
                &runtime.cfg.data_dir,
                &person.id,
            );
            let tickets: Vec<Value> = support_tickets::list_tickets(
                &state.cfg.data_dir,
                &person.id,
                is_manager,
            )
            .into_iter()
            .map(|t| t.to_json())
            .collect();
            let nodes: Vec<Value> = desktop_control::list_nodes_for(
                &state.cfg.data_dir,
                &person.id,
                is_manager,
            )
            .into_iter()
            .map(|n| n.to_json())
            .collect();
            let playbook_recommendations: Vec<Value> = crate::playbooks::recommend_for_person_dir(
                &state.cfg.data_dir,
                &runtime.cfg.data_dir,
                person,
                4,
            )
            .into_iter()
            .map(|r| r.to_json())
            .collect();
            let context_digest =
                crate::context_synthesis::digest_summary_json(&runtime.cfg.data_dir);
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "mode": mode,
                    "management_compiled": cfg!(feature = "management"),
                    "person": {
                        "id": person.id,
                        "name": person.name,
                        "role": person.role,
                    },
                    "identity": identity.to_json(),
                    "main_thread": main_thread,
                    "tasks": tasks,
                    "files": files,
                    "active_swarm": active_swarm,
                    "harness_summary": harness_summary,
                    "playbook_recommendations": playbook_recommendations,
                    "context_digest": context_digest,
                    "tickets": tickets,
                    "nodes": nodes,
                }),
            )
        }
        ("GET", "/api/identity") => {
            let identity = crate::agent_identity::load_or_init(&runtime.cfg.data_dir, &person.id);
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "identity": identity.to_json(),
                }),
            )
        }
        ("PUT" | "POST" | "PATCH", "/api/identity") => {
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) if v.is_object() => v,
                _ => return Some(respond_err(stream, 400, "request body must be a JSON object")),
            };
            match crate::agent_identity::apply_update(
                &runtime.cfg.data_dir,
                &person.id,
                &parsed,
                "user",
            ) {
                Ok((id, notes)) => {
                    {
                        let mut store = runtime.store.lock().unwrap();
                        store.reload();
                        store.set_main_title(&id.name);
                    }
                    state.events.publish(
                        "identity_updated",
                        &person.id,
                        "",
                        "main",
                        json!({
                            "thread_id": "main",
                            "identity": id.to_json(),
                        }),
                    );
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "identity": id.to_json(),
                            "notes": notes,
                        }),
                    )
                }
                Err(msg) => respond_err(stream, 400, &msg),
            }
        }
        ("POST", "/api/identity/reroll") => {
            match crate::agent_identity::reroll_seed(&runtime.cfg.data_dir, &person.id) {
                Ok(id) => {
                    {
                        let mut store = runtime.store.lock().unwrap();
                        store.reload();
                        store.set_main_title(&id.name);
                    }
                    state.events.publish(
                        "identity_updated",
                        &person.id,
                        "",
                        "main",
                        json!({
                            "thread_id": "main",
                            "identity": id.to_json(),
                        }),
                    );
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "identity": id.to_json(),
                        }),
                    )
                }
                Err(msg) => respond_err(stream, 500, &msg),
            }
        }
        ("GET", "/api/harness/status") => {
            respond_json(
                stream,
                200,
                &harness_steward::status_json(
                    &state.cfg.data_dir,
                    &runtime.cfg.data_dir,
                    &person.id,
                ),
            )
        }
        ("POST", "/api/harness/reconcile") => {
            let eff = effective_cfg(state, runtime);
            let lib = state.library.lock().unwrap().clone();
            match harness_steward::HarnessSteward::reconcile(
                &state.cfg.data_dir,
                &eff,
                &person.id,
                &lib,
                Some(&state.events),
            ) {
                Ok(rep) => respond_json(stream, 200, &rep.to_json()),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("POST", path) if path.starts_with("/api/ui-cards/") && path.ends_with("/action") => {
            let raw_id = path
                .strip_prefix("/api/ui-cards/")
                .and_then(|s| s.strip_suffix("/action"))
                .unwrap_or("")
                .trim();
            let card_id = percent_decode(raw_id).trim().to_string();
            if card_id.is_empty() || card_id.contains('/') || card_id.contains("..") {
                return Some(respond_err(stream, 400, "invalid card id"));
            }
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
            let action = parsed["action"].as_str().unwrap_or("").trim();
            if !matches!(
                action,
                "approve" | "deny" | "revise" | "submit" | "choose" | "dismiss" | "oauth_complete"
            ) {
                return Some(respond_err(stream, 400, "unsupported card action"));
            }
            if card_id.starts_with("space-") {
                return Some(super::routes_spaces::card_action(stream, state, person, runtime, &card_id, &parsed));
            }
            let stored = ui_cards::get_card(&runtime.cfg.data_dir, &card_id).or_else(|| {
                let store = runtime.store.lock().unwrap();
                for t in &store.threads {
                    for m in &t.messages {
                        if let Some(c) = m.ui_cards.iter().find(|c| c.id() == card_id) {
                            return Some(ui_cards::StoredUiCard {
                                thread_id: t.id.clone(),
                                message_id: m.id.clone(),
                                updated_ms: m.ts_ms,
                                card: c.clone(),
                            });
                        }
                    }
                }
                None
            });
            let Some(mut stored) = stored else {
                return Some(respond_err(stream, 404, "ui card not found"));
            };
            let mut outcome_msg: Option<String> = None;
            let origin = request_origin_from(req);
            match &mut stored.card {
                crate::contracts::UiCard::PermissionGateCard {
                    decision_id,
                    status,
                    ..
                } => {
                    let target_dec = parsed["decision_id"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(decision_id.as_str())
                        .to_string();
                    match action {
                        "approve" | "deny" => {
                            let approve = action == "approve";
                            let (_, out) = match settle_decision_for_card_action(
                                state,
                                person,
                                runtime,
                                &target_dec,
                                approve,
                            ) {
                                Ok(v) => v,
                                Err((code, msg)) => return Some(respond_err(stream, code, &msg)),
                            };
                            *status = card_end(if approve { "approved" } else { "denied" }, &out).to_string();
                            outcome_msg = Some(out);
                        }
                        "revise" | "dismiss" => {
                            *status = if action == "revise" {
                                "revised".to_string()
                            } else {
                                "denied".to_string()
                            };
                            if let Some(note) = parsed["note"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let clean_note = crate::contracts::scrub_user_text(note);
                                let taken = action == "revise" && revise_pending(state, person, runtime, &stored.thread_id, decision_id, &clean_note);
                                if !taken && !stored.thread_id.is_empty() {
                                    runtime.store.lock().unwrap().push(
                                        &stored.thread_id,
                                        "step",
                                        &format!("Revision requested: {clean_note}"),
                                    );
                                }
                                outcome_msg = Some(clean_note);
                            }
                        }
                        _ => return Some(respond_err(stream, 400, "invalid action for PermissionGateCard")),
                    }
                }
                crate::contracts::UiCard::SetupWizardCard {
                    plugin_id,
                    oauth_start_url,
                    status,
                    connected_label,
                    fields,
                    ..
                } => match action {
                    "submit" => {
                        let vals = &parsed["values"];
                        let _ = crate::plugins::toggle_plugin(
                            &runtime.cfg.data_dir,
                            plugin_id,
                            Some(true),
                            None,
                        );
                        if let Some(provider) = crate::plugin_cloud::provider_for_plugin(plugin_id) {
                            if let Some(cid) = vals["client_id"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let app_cfg = json!({
                                    "provider": provider,
                                    "client_id": cid,
                                    "client_secret": vals["client_secret"].as_str().unwrap_or(""),
                                    "tenant": vals["tenant"].as_str().unwrap_or("common"),
                                });
                                if let Err((code, msg)) = crate::plugin_cloud::save_oauth_app_config(
                                    &state.cfg.data_dir,
                                    &app_cfg,
                                ) {
                                    return Some(respond_err(stream, code, &msg));
                                }
                            }
                            if let Ok(live_url) = crate::plugin_cloud::start_oauth_flow(
                                &state.cfg.data_dir,
                                &person.id,
                                &runtime.cfg.data_dir,
                                provider,
                                &origin,
                                "/",
                            ) {
                                *oauth_start_url = Some(live_url);
                                *status = "connecting".to_string();
                                outcome_msg = Some("OAuth sign-in URL ready".to_string());
                            } else {
                                *status = "connected".to_string();
                                *connected_label = Some("Configured".to_string());
                                outcome_msg = Some("Plugin enabled".to_string());
                            }
                        } else {
                            // Each field the card asked for goes to the person's vault, under the name the app reads it by.
                            for f in fields.iter() {
                                let Some(val) = vals[f.name.as_str()].as_str().map(str::trim).filter(|s| !s.is_empty()) else { continue };
                                let sec_name = format!("plugin:{plugin_id}:{}", f.name);
                                if let Err(e) = crate::secret_store::set_secret(&runtime.cfg.data_dir, &sec_name, val) {
                                    return Some(respond_err(stream, 500, &e));
                                }
                            }
                            if plugin_id.starts_with(crate::app_connect::PREFIX) {
                                crate::app_connect::bind_to_address(&runtime.cfg.data_dir, plugin_id);
                            }
                            *status = "connected".to_string();
                            // An app's key is only tried on its first call, so the card does not claim more than it knows.
                            *connected_label = Some(if plugin_id.starts_with(crate::app_connect::PREFIX) { "Key saved" } else { "Connected" }.to_string());
                            outcome_msg = Some(format!("Configured {plugin_id}"));
                        }
                    }
                    "oauth_complete" => {
                        *status = "connected".to_string();
                        *connected_label = Some("Connected".to_string());
                        outcome_msg = Some("OAuth connection completed".to_string());
                    }
                    "dismiss" => {
                        *status = "dismissed".to_string();
                        outcome_msg = Some("Setup dismissed".to_string());
                    }
                    _ => return Some(respond_err(stream, 400, "invalid action for SetupWizardCard")),
                },
                crate::contracts::UiCard::QuickChoiceCard {
                    id,
                    choices,
                    selected_id,
                    ..
                } => match action {
                    "choose" => {
                        let cid = parsed["choice_id"].as_str().unwrap_or("").trim();
                        if cid.is_empty() || !choices.iter().any(|c| c.id == cid) {
                            return Some(respond_err(stream, 400, "valid choice_id is required"));
                        }
                        outcome_msg = Some(format!("Selected {cid}"));
                        if let Some(gid) = id.strip_prefix(GOAL_GRADE_PREFIX) {
                            grade_goal(state, &runtime.cfg.data_dir, &person.id, gid, cid == "good");
                        }
                        if let Some(rev) = id.strip_prefix(ui_cards::UNDO_DELETE_PREFIX) {
                            if selected_id.is_some() {
                                return Some(respond_err(stream, 409, "already put back"));
                            }
                            match crate::file_history::restore_deleted(
                                &runtime.cfg.data_dir,
                                &runtime.cfg.workspace_dir,
                                rev,
                            ) {
                                Ok(restored) => {
                                    outcome_msg = Some(format!("Put back {}", restored.path));
                                }
                                Err(e) => return Some(respond_err(stream, 409, &e)),
                            }
                        }
                        // A question the agent paused on: the chosen answer lets its run carry on.
                        if let Some(label) = id.strip_prefix("choice-").and_then(|dec| {
                            let label = choices.iter().find(|c| c.id == cid)?.label.clone();
                            let run = pipelines::find_run_by_checkpoint_id(&runtime.cfg.data_dir, dec)?;
                            Some((label, run.run_id))
                        }) {
                            let env = pipeline_exec_env(
                                state,
                                person,
                                runtime,
                                &ToolCtx {
                                    library: state.library.clone(),
                                    root_data_dir: state.cfg.data_dir.clone(),
                                    person_id: person.id.clone(),
                                },
                            );
                            if let Err((code, msg)) = pipelines::resume_pipeline(env, &label.1, &json!({"action": "answer", "choice": label.0}), true) {
                                return Some(respond_err(stream, code, &msg));
                            }
                        }
                        *selected_id = Some(cid.to_string());
                    }
                    "dismiss" => {
                        outcome_msg = Some("Choice dismissed".to_string());
                    }
                    _ => return Some(respond_err(stream, 400, "invalid action for QuickChoiceCard")),
                },
                crate::contracts::UiCard::SwarmProgressCard { status, .. } => {
                    if action == "dismiss" {
                        *status = "done".to_string();
                    }
                }
                _ => {}
            }

            if let Err(e) = ui_cards::upsert_card(
                &runtime.cfg.data_dir,
                &stored.thread_id,
                &stored.message_id,
                &stored.card,
            ) {
                return Some(respond_err(stream, 500, &e));
            }
            if stored.thread_id.starts_with("sp-") {
                spaces::store(&state.cfg.data_dir, &stored.thread_id).lock().unwrap_or_else(|p| p.into_inner()).update_ui_card(&stored.card);
            }
            if let Some((tid, mid)) = runtime.store.lock().unwrap().update_ui_card(&stored.card) {
                if stored.thread_id.is_empty() {
                    stored.thread_id = tid;
                }
                if stored.message_id.is_empty() {
                    stored.message_id = mid;
                }
            }
            let status_str = stored.card.to_json()["status"]
                .as_str()
                .unwrap_or("resolved")
                .to_string();
            state.events.publish(
                "ui_card_resolve",
                &person.id,
                "",
                &stored.thread_id,
                json!({
                    "thread_id": stored.thread_id,
                    "card_id": stored.card.id(),
                    "status": status_str,
                    "card": stored.card.to_json(),
                }),
            );
            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "card": stored.card.to_json(),
                    "outcome": outcome_msg,
                }),
            )
        }
        ("GET", path) if path.starts_with("/api/threads/") => {
            let id = path.trim_start_matches("/api/threads/");
            let store = runtime.store.lock().unwrap();
            match store.thread_json(id) {
                Some(mut v) => {
                    show_settled_cards(&mut v, &runtime.cfg.data_dir);
                    respond_json(stream, 200, &v)
                }
                None => respond_err(stream, 404, "thread not found"),
            }
        }
        ("POST", path) if path.starts_with("/api/apps/") && path.ends_with("/agent-message") => {
            let app_id = path
                .strip_prefix("/api/apps/")
                .and_then(|s| s.strip_suffix("/agent-message"))
                .unwrap_or("")
                .trim();
            if app_id.is_empty() || app_id.contains('/') || !crate::valid_person_id(app_id) {
                return Some(respond_err(stream, 404, "app not found"));
            }
            let app = {
                let lib = state.library.lock().unwrap();
                lib.get(app_id).filter(|i| i.kind == "app")
            };
            let Some(app) = app else {
                return Some(respond_err(stream, 404, "app not found"));
            };
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    return Some(respond_err(stream, 400, "request body is not valid JSON"))
                }
            };
            let cfg = effective_cfg(state, runtime);
            match crate::app_relay::run_app_agent_message(&cfg, &app, &parsed) {
                Ok(resp) => respond_json(stream, 200, &resp),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", path) if path.starts_with("/api/apps/") && path.ends_with("/relay") => {
            let app_id = path
                .strip_prefix("/api/apps/")
                .and_then(|s| s.strip_suffix("/relay"))
                .unwrap_or("")
                .trim();
            if app_id.is_empty() || app_id.contains('/') || !crate::valid_person_id(app_id) {
                return Some(respond_err(stream, 404, "app not found"));
            }
            let app = {
                let lib = state.library.lock().unwrap();
                lib.get(app_id).filter(|i| i.kind == "app")
            };
            let Some(app) = app else {
                return Some(respond_err(stream, 404, "app not found"));
            };
            let parsed: Value = match serde_json::from_slice::<Value>(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    return Some(respond_err(stream, 400, "request body is not valid JSON"))
                }
            };
            match crate::app_relay::relay_app_session(
                &runtime.cfg.data_dir,
                &runtime.store,
                &app,
                &parsed,
            ) {
                Ok(resp) => respond_json(stream, 200, &resp),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        _ => return None,
    })
}

fn strip_markdown_for_speech(input: &str) -> String {
    let mut no_fences = String::with_capacity(input.len());
    let mut in_fence = false;
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let mut l = trimmed
            .trim_start_matches('#')
            .trim_start()
            .to_string();
        if l.starts_with("- ") || l.starts_with("* ") {
            l = l[2..].to_string();
        }
        no_fences.push_str(&l);
        no_fences.push(' ');
    }
    // Strip markdown links [label](url) -> label
    let mut link_cleaned = String::with_capacity(no_fences.len());
    let mut rest = no_fences.as_str();
    while let Some(open_br) = rest.find('[') {
        link_cleaned.push_str(&rest[..open_br]);
        let after_br = &rest[open_br + 1..];
        if let Some(close_br) = after_br.find("](") {
            let label = &after_br[..close_br];
            let after_paren = &after_br[close_br + 2..];
            if let Some(close_paren) = after_paren.find(')') {
                link_cleaned.push_str(label);
                rest = &after_paren[close_paren + 1..];
                continue;
            }
        }
        link_cleaned.push('[');
        rest = after_br;
    }
    link_cleaned.push_str(rest);

    let stripped: String = link_cleaned
        .chars()
        .filter(|c| !matches!(c, '`' | '*' | '_'))
        .collect();
    let collapsed = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.replace("Rune", "workflow")
}


/// Whether a chat or voice request is the person themself rather than a program
/// holding an API key.
fn from_a_person(req: &Request) -> bool {
    req.api_key_header.is_none()
        && !auth::extract_bearer_token(req.authorization.as_deref())
            .is_some_and(|token| token.starts_with(auth::API_KEY_PREFIX))
}

/// A goal's run ended: tell the person in the main chat, with the output, and ask how it did.
fn finish_goal(person_dir: &std::path::Path, store: &SharedStore, goal_id: &str, summary: &str, files: &[String]) {
    let Some(goal) = crate::goal_loops::get_goal(person_dir, goal_id) else { return };
    if goal.status == "stopped" {
        return;
    }
    // Ended for going round in circles: not finished, so no "how did it do".
    if summary.starts_with(crate::STUCK_PREFIX) {
        let _ = crate::goal_loops::stop_goal(person_dir, goal_id, Some("stuck, needs your answer"));
        store.lock().unwrap().push("main", "assistant", &format!("Stopped: {}\n\n{}", goal.title, summary.trim()));
        return;
    }
    let _ = crate::goal_loops::set_goal_status(person_dir, goal_id, "achieved", Some("Finished, ready for your review".to_string()));
    let mut text = format!("Finished: {}\n\n{}", goal.title, summary.trim());
    if !files.is_empty() {
        text.push_str(&format!("\n\nFiles: {}", files.iter().take(8).cloned().collect::<Vec<_>>().join(", ")));
    }
    let choice = |id: &str, label: &str, d: &str| crate::contracts::UiChoice { id: id.to_string(), label: label.to_string(), description: Some(d.to_string()) };
    let card = crate::contracts::UiCard::QuickChoiceCard {
        id: format!("{GOAL_GRADE_PREFIX}{goal_id}"),
        prompt: "How did it do?".to_string(),
        choices: vec![choice("good", "Good", "Keep working this way"), choice("fix", "Needs a fix", "Your assistant and its helpers learn from this")],
        selected_id: None,
    };
    store.lock().unwrap().push_message_with_meta("main", "assistant", &text, Vec::new(), vec![card], None);
}

/// A goal's run broke off: say so where the person is looking, not only in the goal's own thread.
fn fail_goal(person_dir: &std::path::Path, store: &SharedStore, goal_id: &str, error: &str) {
    let Some(goal) = crate::goal_loops::get_goal(person_dir, goal_id) else { return };
    if goal.status == "stopped" {
        return;
    }
    let _ = crate::goal_loops::stop_goal(person_dir, goal_id, Some("the run stopped before it finished"));
    // Sentences written for the person are shown as they are; anything else is technical and stays in the goal's thread.
    let plain = error.starts_with("I ") || error.starts_with(tripwire::HALT_PREFIX);
    let why = if plain { error } else { "Something went wrong before it finished. Ask me to carry on and I will pick it up." };
    store.lock().unwrap().push("main", "assistant", &format!("Stopped: {}\n\n{why}", goal.title));
}

/// The person graded a finished goal: the helpers it drew on learn from it.
fn grade_goal(state: &AppState, person_dir: &std::path::Path, person_id: &str, goal_id: &str, good: bool) {
    let Some(goal) = crate::goal_loops::get_goal(person_dir, goal_id) else { return };
    let mut lib = state.library.lock().unwrap();
    for h in &goal.helpers {
        let Some(item) = lib.get(h) else { continue };
        let rec = crate::self_improve::OutcomeRecord {
            id: String::new(), ts_ms: records::now_millis(), person_id: person_id.to_string(), artifact_kind: item.kind.clone(),
            artifact_id: item.id.clone(), artifact_version: item.version.max(1), run_id: goal.thread_id.clone(), task: goal.objective.clone(),
            approved: Some(good), edits_needed: u32::from(!good), reruns: 0, time_saved_mins: 0.0, explicit_score: None, quality_score: 0.0,
            feedback: (!good).then(|| "the person said the finished goal needed a fix".to_string()),
        };
        crate::self_improve::record_outcome(&state.cfg.data_dir, Some(&mut lib), rec);
    }
}

#[cfg(test)]
mod settled_card_tests {
    use super::*;

    #[test]
    fn a_summary_beside_an_approval_card_follows_the_record_not_the_agents_words() {
        let dir = std::env::temp_dir().join(format!("ergon-settled-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let thread = || json!({"id": "main", "messages": [{"ui_cards": [{"kind": "PermissionGateCard", "decision_id": "d1", "status": "pending"}, {"kind": "SummaryCard", "title": "Needs your yes", "status": "Whatever", "summary": "Parked, to be looked at later"}]}, {"ui_cards": [{"kind": "SummaryCard", "status": "On track", "summary": "Other"}]}]});
        let write = |status: &str| std::fs::write(records::decisions_path(&dir), json!({"decisions": [{"id": "d1", "status": status, "outcome": "Done. Erased.", "thread_id": "main"}]}).to_string()).unwrap();
        write("pending");
        let mut t = thread();
        show_settled_cards(&mut t, &dir);
        assert_eq!(t["messages"][0]["ui_cards"][1]["summary"], "Parked, to be looked at later");
        write("denied");
        let mut t = thread();
        show_settled_cards(&mut t, &dir);
        let c = &t["messages"][0]["ui_cards"][1];
        assert_eq!((c["status"].clone(), c["title"].clone(), c["summary"].clone()), (json!("Not approved"), json!("Not approved"), json!("You said no, so nothing was changed.")));
        write("approved");
        let mut t = thread();
        t["messages"][0]["role"] = json!("assistant");
        t["messages"][0]["content"] = json!("Filed, waiting on your yes.");
        t["messages"][0]["ui_cards"][1]["fields"] = json!([{"label": "State", "value": "Filed, waiting for your yes"}]);
        show_settled_cards(&mut t, &dir);
        assert_eq!(t["messages"][0]["ui_cards"][1]["summary"], "Done. Erased.");
        assert_eq!(t["messages"][0]["ui_cards"][1]["fields"][0]["value"], "Approved");
        assert!(t["messages"][0]["content"].as_str().unwrap().ends_with("Done. Erased."));
        assert_eq!(t["messages"][1]["ui_cards"][0]["summary"], "Other", "cards of other messages are left alone");
    }
}
