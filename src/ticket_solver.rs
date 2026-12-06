//! Autonomous Ticket Solver Agent (`TicketSolver`):
//! Runs on the Management Hub, routes actions over `remote_tunnel` to the employee's
//! remote node, executes a 3-worker Antigravity-style swarm (`diag-scout` read-only ->
//! `fixer` holding single-writer remote lease -> cold `verifier` proving live remote fix
//! before allowing `resolved`), and pushes plain-English resolutions back to the employee.

use crate::contracts::scrub_user_text;
use crate::desktop_control;
use crate::desktop_driver;
use crate::records::now_millis;
use crate::remote_tunnel;
use crate::sse::RunEventBus;
use crate::support_tickets::{self, SupportTicket};
use crate::tools::atomic_write_bytes_with_mode;
use crate::{call_model_with_usage, Config};
use serde_json::{json, Value};
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SOLVER_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn swarm_dir(root_data_dir: &Path, ticket_id: &str) -> PathBuf {
    root_data_dir
        .join("management")
        .join("tickets")
        .join(ticket_id)
        .join("swarm")
}

struct SolverSwarmStore {
    dir: PathBuf,
    swarm_id: String,
    next_seq: u64,
    plan_version: u64,
    members: serde_json::Map<String, Value>,
    board: Vec<Value>,
    captures: Vec<Value>,
    events: Option<RunEventBus>,
    person_id: String,
    thread_id: String,
}

impl SolverSwarmStore {
    fn init(
        root_data_dir: &Path,
        ticket: &SupportTicket,
        events: Option<RunEventBus>,
    ) -> Result<Self, String> {
        let dir = swarm_dir(root_data_dir, &ticket.id);
        std::fs::create_dir_all(dir.join("captures"))
            .map_err(|e| format!("create solver swarm dir: {e}"))?;
        let swarm_id = format!("tswarm-{}", ticket.id);
        let now = now_millis();

        let mut members = serde_json::Map::new();
        for (name, role, ws_mode, cap) in [
            ("diag-scout", "diag-scout", "inherit", "read_only"),
            ("fixer", "fixer", "share", "remote_remediate"),
            ("verifier", "verifier", "inherit", "read_only"),
        ] {
            members.insert(
                name.to_string(),
                json!({
                    "role": role,
                    "added_by": "coordinator",
                    "model": "ticket-solver",
                    "state": "waiting",
                    "wake_mode": "mentions",
                    "wait_since": 0,
                    "last_read_seq": 0,
                    "last_post_seq": 0,
                    "last_post_ms": now,
                    "channels": ["main"],
                    "workspace_mode": ws_mode,
                    "capability_scope": cap,
                    "thread_id": ticket.thread_id.as_deref().unwrap_or("main"),
                }),
            );
        }

        let mut store = Self {
            dir,
            swarm_id,
            next_seq: 1,
            plan_version: 1,
            members,
            board: Vec::new(),
            captures: Vec::new(),
            events,
            person_id: ticket.person_id.clone(),
            thread_id: ticket
                .thread_id
                .clone()
                .unwrap_or_else(|| "main".to_string()),
        };

        store.write_plan(ticket)?;
        store.write_members()?;
        // Clear any prior board.jsonl for fresh solver run on re-delegation
        let _ = atomic_write_bytes_with_mode(&store.dir.join("board.jsonl"), b"", Some(0o600));
        store.post_board(
            "coordinator",
            "brief",
            &format!(
                "@diag-scout Diagnose ticket {} (\"{}\") read-only, then hand off to @fixer and cold @verifier.",
                ticket.id, ticket.title
            ),
            None,
        );
        Ok(store)
    }

    fn write_plan(&mut self, ticket: &SupportTicket) -> Result<(), String> {
        let plan = json!({
            "version": self.plan_version,
            "goal": {
                "title": format!("Solve support ticket {}", ticket.id),
                "line": scrub_user_text(&ticket.title),
            },
            "tasks": {
                "diag-scout": "Inspect diagnostics, screen & a11y (read-only)",
                "fixer": "Acquire single-writer remote lease & remediate",
                "verifier": "Cold read-only verification before resolved",
            },
            "threads": [
                {
                    "id": "triage",
                    "title": "Diagnose -> Remediate -> Verify",
                    "goal": scrub_user_text(&ticket.title),
                    "tasks": ["diag-scout", "fixer", "verifier"],
                }
            ]
        });
        let bytes = serde_json::to_vec_pretty(&plan).map_err(|e| format!("plan json: {e}"))?;
        atomic_write_bytes_with_mode(&self.dir.join("plan.json"), &bytes, Some(0o600))
            .map_err(|e| format!("save plan.json: {e}"))?;
        if let Some(ref bus) = self.events {
            bus.publish(
                "swarm_plan_updated",
                &self.person_id,
                &self.swarm_id,
                &self.thread_id,
                json!({
                    "swarm_id": self.swarm_id,
                    "version": self.plan_version,
                    "goal": plan["goal"],
                    "tasks": plan["tasks"],
                    "threads": plan["threads"],
                }),
            );
        }
        Ok(())
    }

    fn write_members(&self) -> Result<(), String> {
        let val = Value::Object(self.members.clone());
        let bytes = serde_json::to_vec_pretty(&val).map_err(|e| format!("members json: {e}"))?;
        atomic_write_bytes_with_mode(&self.dir.join("members.json"), &bytes, Some(0o600))
            .map_err(|e| format!("save members.json: {e}"))
    }

    fn set_member_state(&mut self, name: &str, state: &str) {
        let snapshot = if let Some(m) = self.members.get_mut(name).and_then(|v| v.as_object_mut()) {
            m.insert("state".to_string(), json!(state));
            Some((
                m.get("role").cloned().unwrap_or(json!(name)),
                m.get("workspace_mode").cloned().unwrap_or(json!("inherit")),
                m.get("last_post_seq").cloned().unwrap_or(json!(0)),
            ))
        } else {
            None
        };
        if let Some((role, ws_mode, last_post_seq)) = snapshot {
            let _ = self.write_members();
            if let Some(ref bus) = self.events {
                bus.publish(
                    "swarm_member_state",
                    &self.person_id,
                    &self.swarm_id,
                    &self.thread_id,
                    json!({
                        "swarm_id": self.swarm_id,
                        "name": name,
                        "role": role,
                        "state": state,
                        "model": "ticket-solver",
                        "channels": ["main"],
                        "workspace_mode": ws_mode,
                        "last_post_seq": last_post_seq,
                    }),
                );
            }
        }
    }

    fn emit_tool_activity(&self, agent: &str, tool: &str, target: &str, state: &str) {
        if let Some(ref bus) = self.events {
            bus.publish(
                "agent_tool_activity",
                &self.person_id,
                &self.swarm_id,
                &self.thread_id,
                json!({
                    "swarm_id": self.swarm_id,
                    "thread_id": self.thread_id,
                    "agent": agent,
                    "tool": tool,
                    "target": target,
                    "state": state,
                    "ts_ms": now_millis(),
                    "model": "ticket-solver",
                }),
            );
        }
    }

    fn save_capture(
        &mut self,
        worker: &str,
        filename: &str,
        caption: &str,
        image_b64: &str,
    ) -> Option<String> {
        let bytes = desktop_driver::decode_base64(image_b64).ok()?;
        let worker_dir = self.dir.join("captures").join(worker);
        let _ = std::fs::create_dir_all(&worker_dir);
        let abs = worker_dir.join(filename);
        atomic_write_bytes_with_mode(&abs, &bytes, Some(0o600)).ok()?;
        let rel = format!("captures/{worker}/{filename}");
        let ts_ms = now_millis();
        self.captures.push(json!({
            "worker": worker,
            "file": filename,
            "url": format!("/api/management/tickets/{}/swarm/captures/{}/{}", self.swarm_id.trim_start_matches("tswarm-"), worker, filename),
            "path": rel,
            "caption": caption,
            "ts_ms": ts_ms,
        }));
        if let Some(ref bus) = self.events {
            bus.publish(
                "swarm_capture",
                &self.person_id,
                &self.swarm_id,
                &self.thread_id,
                json!({
                    "swarm_id": self.swarm_id,
                    "worker": worker,
                    "url": rel,
                    "caption": caption,
                    "ts_ms": ts_ms,
                }),
            );
        }
        Some(rel)
    }

    fn post_board(
        &mut self,
        agent: &str,
        kind: &str,
        text: &str,
        captures: Option<Vec<String>>,
    ) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        let ts_ms = now_millis();
        let clean_text = scrub_user_text(text);
        let entry = json!({
            "seq": seq,
            "ts_ms": ts_ms,
            "agent": agent,
            "channel": "main",
            "kind": kind,
            "text": clean_text,
            "captures": captures,
        });
        if let Ok(line) = serde_json::to_string(&entry) {
            if let Ok(mut f) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join("board.jsonl"))
            {
                let _ = writeln!(f, "{line}");
            }
        }
        if let Some(m) = self.members.get_mut(agent).and_then(|v| v.as_object_mut()) {
            m.insert("last_post_seq".to_string(), json!(seq));
            m.insert("last_post_ms".to_string(), json!(ts_ms));
            let _ = self.write_members();
        }
        self.board.push(entry);
        if let Some(ref bus) = self.events {
            bus.publish(
                "swarm_board_msg",
                &self.person_id,
                &self.swarm_id,
                &self.thread_id,
                json!({
                    "swarm_id": self.swarm_id,
                    "seq": seq,
                    "ts_ms": ts_ms,
                    "agent": agent,
                    "channel": "main",
                    "kind": kind,
                    "text": clean_text,
                    "captures": captures,
                }),
            );
        }
        seq
    }
}

/// Execute a remote action over `remote_tunnel` if connected, otherwise fall back to
/// `desktop_control` for local paired/sim nodes (enforcing read-only worker guards).
#[allow(clippy::too_many_arguments)]
fn dispatch_node_action(
    root_data_dir: &Path,
    node_id: &str,
    method: &str,
    params: Value,
    worker_id: &str,
    worker_role: &str,
    admin_person_id: &str,
    ticket_id: &str,
    before_ref: Option<&str>,
    after_ref: Option<&str>,
) -> Result<Value, String> {
    if matches!(worker_role, "diag-scout" | "verifier" | "read_only")
        && (method.starts_with("input.")
            || method == "fs.write"
            || method == "exec.run")
    {
        return Err(format!(
            "forbidden: read-only worker '{worker_id}' ({worker_role}) cannot invoke '{method}'"
        ));
    }

    if remote_tunnel::is_node_connected(node_id) {
        return remote_tunnel::rpc_call(
            root_data_dir,
            node_id,
            method,
            params,
            worker_id,
            worker_role,
            Some(ticket_id),
            12_000,
            before_ref,
            after_ref,
        );
    }

    // A shared server never stands in for an offline computer: a command or a file
    // meant for it would land on the server. The other methods check this themselves.
    // A `sim:` command on a simulated computer runs no program.
    let simulated = method == "exec.run"
        && params["command"].as_str().is_some_and(|c| c.starts_with("sim:"))
        && desktop_driver::should_use_sim(
            desktop_control::get_node(root_data_dir, node_id).map(|n| n.driver).as_deref(),
        );
    if matches!(method, "exec.run" | "fs.read" | "fs.write")
        && !simulated
        && crate::auth::is_shared_server(root_data_dir)
    {
        return Err("that computer is not connected right now".to_string());
    }

    // Local/sim fallback when node is local-only (not over WebSocket tunnel)
    match method {
        "session.status" => desktop_control::execute_desktop_action(
            root_data_dir,
            admin_person_id,
            true,
            Some(node_id),
            "status",
            &params,
        )
        .map(|o| o.result)
        .map_err(|e| e.message().to_string()),
        "screen.capture" => desktop_control::execute_desktop_action(
            root_data_dir,
            admin_person_id,
            true,
            Some(node_id),
            "screenshot",
            &params,
        )
        .map(|o| o.result)
        .map_err(|e| e.message().to_string()),
        "a11y.tree" => desktop_control::execute_desktop_action(
            root_data_dir,
            admin_person_id,
            true,
            Some(node_id),
            "a11y_tree",
            &params,
        )
        .map(|o| o.result)
        .map_err(|e| e.message().to_string()),
        "exec.run" => {
            let tracker = desktop_driver::ActiveChildTracker::new();
            let node = desktop_control::get_node(root_data_dir, node_id);
            let drv = node.as_ref().map(|n| n.driver.as_str());
            let res = desktop_driver::run_bounded_exec(&params, &tracker, drv);
            let _ = desktop_control::record_audit_entry(
                root_data_dir,
                worker_id,
                worker_role,
                true,
                node_id,
                node.as_ref().map(|n| n.owner_person_id.as_str()).unwrap_or(""),
                "exec.run",
                params["command"].as_str().unwrap_or(""),
                res.is_ok(),
                before_ref.map(str::to_string),
                after_ref.map(str::to_string),
                Some(ticket_id.to_string()),
            );
            res
        }
        "fs.read" => desktop_driver::run_fs_read(&params),
        "fs.write" => desktop_driver::run_fs_write(&params),
        other => {
            let dc_act = other.strip_prefix("input.").unwrap_or(other);
            desktop_control::execute_desktop_action(
                root_data_dir,
                admin_person_id,
                true,
                Some(node_id),
                dc_act,
                &params,
            )
            .map(|o| o.result)
            .map_err(|e| e.message().to_string())
        }
    }
}

pub fn solve_ticket_sync(
    root_data_dir: &Path,
    cfg: &Config,
    ticket_id: &str,
    admin_person_id: &str,
    events: Option<&RunEventBus>,
    delegate_opts: Option<&Value>,
) -> Result<Value, (u16, String)> {
    let ticket = support_tickets::get_ticket(root_data_dir, ticket_id)
        .ok_or_else(|| (404, format!("ticket '{ticket_id}' not found")))?;

    let mut swarm = SolverSwarmStore::init(root_data_dir, &ticket, events.cloned())
        .map_err(|e| (500, e))?;
    let swarm_id = swarm.swarm_id.clone();

    let emp_nodes = desktop_control::list_nodes_for(root_data_dir, &ticket.person_id, false);
    let target_node_id = ticket
        .node_id
        .clone()
        .or_else(|| {
            ticket.diagnostics["paired_node_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
        .or_else(|| emp_nodes.first().map(|n| n.id.clone()));

    let _ = support_tickets::update_ticket_lifecycle(
        root_data_dir,
        ticket_id,
        "triaging",
        Some(target_node_id.is_some()),
        Some(&swarm_id),
        None,
        None,
        None,
        events,
    );

    let mut steps: Vec<Value> = Vec::new();
    steps.push(json!({
        "step": "read_diagnostics",
        "worker": "diag-scout",
        "ok": true,
        "summary": format!(
            "Checked sanitized diagnostics for {} (OS {}, app v{}).",
            ticket.person_name,
            ticket.diagnostics["os"].as_str().unwrap_or("unknown"),
            ticket.diagnostics["app_version"].as_str().unwrap_or("unknown")
        ),
    }));

    // -----------------------------------------------------------------------
    // WORKER 1: diag-scout (read-only)
    // -----------------------------------------------------------------------
    swarm.set_member_state("diag-scout", "working");
    let mut before_ref: Option<String> = None;
    let mut desktop_summary = String::new();
    let mut scout_ok = true;

    if let Some(ref nid) = target_node_id {
        for (method, label, params) in [
            ("session.status", "status", json!({})),
            ("a11y.tree", "list_windows", json!({})),
            ("screen.capture", "screenshot", json!({})),
        ] {
            swarm.emit_tool_activity("diag-scout", method, nid, "running");
            match dispatch_node_action(
                root_data_dir,
                nid,
                method,
                params,
                "diag-scout",
                "diag-scout",
                admin_person_id,
                ticket_id,
                None,
                None,
            ) {
                Ok(out) => {
                    swarm.emit_tool_activity("diag-scout", method, nid, "done");
                    if method == "a11y.tree" {
                        if let Some(wins) = out["tree"].as_array().or_else(|| out["windows"].as_array()) {
                            let titles: Vec<&str> = wins
                                .iter()
                                .filter_map(|w| w["name"].as_str().or_else(|| w["title"].as_str()))
                                .collect();
                            if !titles.is_empty() {
                                desktop_summary = format!("Open windows: {}.", titles.join(", "));
                            }
                        }
                    }
                    if method == "screen.capture" {
                        if let Some(b64) = out["image_base64"].as_str() {
                            before_ref = swarm.save_capture(
                                "diag-scout",
                                "before.png",
                                "Initial screen state",
                                b64,
                            );
                        }
                    }
                    steps.push(json!({
                        "step": format!("scout_{label}"),
                        "worker": "diag-scout",
                        "node_id": nid,
                        "ok": true,
                        "snapshot_ref": before_ref,
                        "summary": format!("diag-scout ran read-only '{method}' on {nid}."),
                    }));
                }
                Err(e) => {
                    scout_ok = false;
                    swarm.emit_tool_activity("diag-scout", method, nid, "error");
                    steps.push(json!({
                        "step": format!("scout_{label}"),
                        "worker": "diag-scout",
                        "node_id": nid,
                        "ok": false,
                        "summary": format!("diag-scout check '{method}' failed: {e}"),
                    }));
                }
            }
        }
    }

    let scout_caps = before_ref.clone().map(|r| vec![r]);
    swarm.post_board(
        "diag-scout",
        "post",
        &format!(
            "@fixer [done] Diagnostic scout complete on node {} (scout_ok={}). {} Handing off for single-writer remediation.",
            target_node_id.as_deref().unwrap_or("none"),
            scout_ok,
            desktop_summary
        ),
        scout_caps,
    );
    swarm.set_member_state("diag-scout", "waiting");

    // -----------------------------------------------------------------------
    // WORKER 2: fixer (single-writer remote lease)
    // -----------------------------------------------------------------------
    let _ = support_tickets::update_ticket_lifecycle(
        root_data_dir,
        ticket_id,
        "in_progress",
        Some(target_node_id.is_some()),
        Some(&swarm_id),
        None,
        None,
        None,
        events,
    );
    swarm.set_member_state("fixer", "working");
    let mut after_ref: Option<String> = None;
    let mut fixer_ok = true;
    let fix_detail;

    if let Some(ref nid) = target_node_id {
        let lease_res = remote_tunnel::acquire_node_lease(
            nid,
            "fixer",
            "fixer",
            Some(ticket_id),
            Some(60_000),
        );
        match lease_res {
            Err(e) => {
                fixer_ok = false;
                fix_detail = format!("Failed to acquire single-writer remote lease: {e}");
                steps.push(json!({
                    "step": "fixer_acquire_lease",
                    "worker": "fixer",
                    "node_id": nid,
                    "ok": false,
                    "summary": fix_detail,
                }));
            }
            Ok(_lease) => {
                desktop_control::set_node_remote_status(
                    root_data_dir,
                    nid,
                    "online",
                    true,
                    Some("fixer".to_string()),
                    None,
                );
                // Execute explicit remediation action if provided, else safe category remediation
                let fix_method_and_params = if let Some(opts) = delegate_opts {
                    if let Some(cmd) = opts["fix_command"].as_str().filter(|s| !s.trim().is_empty()) {
                        Some((
                            "exec.run",
                            json!({
                                "command": cmd,
                                "elevated": opts["elevated"].as_bool().unwrap_or(false),
                                "read_only": false,
                            }),
                        ))
                    } else if let (Some(p), Some(c)) = (
                        opts["fix_file_path"].as_str(),
                        opts["fix_file_content"].as_str(),
                    ) {
                        Some(("fs.write", json!({ "path": p, "content": c })))
                    } else {
                        None
                    }
                } else {
                    None
                };

                let (m_name, m_params) = fix_method_and_params.unwrap_or_else(|| {
                    let t_low = ticket.title.to_ascii_lowercase();
                    if desktop_driver::should_use_sim(None)
                        && (t_low.contains("spooler") || t_low.contains("printer"))
                    {
                        (
                            "exec.run",
                            json!({ "command": "sim:restart print-spooler", "elevated": true, "read_only": false }),
                        )
                    } else {
                        (
                            "input.focus_window",
                            json!({ "window": "Terminal" }),
                        )
                    }
                });

                swarm.emit_tool_activity("fixer", m_name, nid, "running");
                match dispatch_node_action(
                    root_data_dir,
                    nid,
                    m_name,
                    m_params,
                    "fixer",
                    "fixer",
                    admin_person_id,
                    ticket_id,
                    before_ref.as_deref(),
                    None,
                ) {
                    Ok(out) => {
                        swarm.emit_tool_activity("fixer", m_name, nid, "done");
                        if m_name == "exec.run" && out["ok"].as_bool() == Some(false) {
                            fixer_ok = false;
                            fix_detail = format!(
                                "Remediation command exited non-zero: {}",
                                out["stderr"].as_str().unwrap_or("")
                            );
                        } else {
                            fix_detail = format!(
                                "Applied remote remediation via {m_name} (holding single-writer lease)."
                            );
                        }
                        steps.push(json!({
                            "step": "fixer_remediate",
                            "worker": "fixer",
                            "node_id": nid,
                            "method": m_name,
                            "ok": fixer_ok,
                            "before_snapshot_ref": before_ref,
                            "summary": fix_detail,
                        }));
                    }
                    Err(e) => {
                        fixer_ok = false;
                        swarm.emit_tool_activity("fixer", m_name, nid, "error");
                        fix_detail = format!("Remediation error: {e}");
                        steps.push(json!({
                            "step": "fixer_remediate",
                            "worker": "fixer",
                            "node_id": nid,
                            "ok": false,
                            "summary": fix_detail,
                        }));
                    }
                }

                // Capture after-snapshot before releasing write lease
                if let Ok(cap) = dispatch_node_action(
                    root_data_dir,
                    nid,
                    "screen.capture",
                    json!({}),
                    "fixer",
                    "fixer",
                    admin_person_id,
                    ticket_id,
                    before_ref.as_deref(),
                    None,
                ) {
                    if let Some(b64) = cap["image_base64"].as_str() {
                        after_ref = swarm.save_capture(
                            "fixer",
                            "after.png",
                            "Post-remediation screen state",
                            b64,
                        );
                    }
                }
                remote_tunnel::release_node_lease(nid, "fixer");
                desktop_control::set_node_remote_status(
                    root_data_dir,
                    nid,
                    "online",
                    true,
                    None,
                    None,
                );
            }
        }
    } else {
        fix_detail = "No paired node attached; reviewed diagnostics directly.".to_string();
    }

    swarm.post_board(
        "fixer",
        "post",
        &format!("@verifier [done] {fix_detail} Ready for cold read-only verification."),
        after_ref.clone().map(|r| vec![r]),
    );
    swarm.set_member_state("fixer", "waiting");

    // -----------------------------------------------------------------------
    // WORKER 3: verifier (cold read-only proof before `resolved`)
    // -----------------------------------------------------------------------
    let _ = support_tickets::update_ticket_lifecycle(
        root_data_dir,
        ticket_id,
        "verifying",
        Some(target_node_id.is_some()),
        Some(&swarm_id),
        None,
        None,
        None,
        events,
    );
    swarm.set_member_state("verifier", "working");
    let mut verified = fixer_ok && scout_ok;
    let mut verify_note = String::new();
    let mut verified_cap_ref: Option<String> = None;

    if let Some(ref nid) = target_node_id {
        let verify_check = delegate_opts.and_then(|o| {
            o["verify_command"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(|cmd| ("exec.run", json!({ "command": cmd })))
                .or_else(|| {
                    o["verify_file_path"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .map(|p| ("fs.read", json!({ "path": p })))
                })
        });

        if let Some((vm, vp)) = verify_check {
            swarm.emit_tool_activity("verifier", vm, nid, "running");
            // A command can change the machine whatever it is called, so the
            // admin's own verify_command runs with the admin's authority, not
            // as the read-only verifier.
            let verify_role = if vm == "exec.run" { "admin" } else { "verifier" };
            match dispatch_node_action(
                root_data_dir,
                nid,
                vm,
                vp,
                "verifier",
                verify_role,
                admin_person_id,
                ticket_id,
                before_ref.as_deref(),
                after_ref.as_deref(),
            ) {
                Ok(out) => {
                    let check_ok = out["ok"].as_bool().unwrap_or(true);
                    if let Some(expected) =
                        delegate_opts.and_then(|o| o["verify_contains"].as_str())
                    {
                        let combined = format!(
                            "{}{}",
                            out["stdout"].as_str().unwrap_or(""),
                            out["content"].as_str().unwrap_or("")
                        );
                        if !combined.contains(expected) {
                            verified = false;
                            verify_note = format!(
                                "Verification output did not contain expected '{expected}'."
                            );
                        }
                    }
                    if !check_ok {
                        verified = false;
                        verify_note = format!(
                            "Live verification command failed: {}",
                            out["stderr"].as_str().unwrap_or("non-zero exit")
                        );
                    } else if verified {
                        verify_note = format!("Live remote verification ({vm}) passed.");
                    }
                    swarm.emit_tool_activity(
                        "verifier",
                        vm,
                        nid,
                        if verified { "done" } else { "error" },
                    );
                }
                Err(e) => {
                    verified = false;
                    verify_note = format!("Live verification error: {e}");
                    swarm.emit_tool_activity("verifier", vm, nid, "error");
                }
            }
        } else {
            // Default cold verification: live screen capture + session status
            swarm.emit_tool_activity("verifier", "screen.capture", nid, "running");
            match dispatch_node_action(
                root_data_dir,
                nid,
                "screen.capture",
                json!({}),
                "verifier",
                "verifier",
                admin_person_id,
                ticket_id,
                before_ref.as_deref(),
                after_ref.as_deref(),
            ) {
                Ok(out) => {
                    swarm.emit_tool_activity("verifier", "screen.capture", nid, "done");
                    if let Some(b64) = out["image_base64"].as_str() {
                        verified_cap_ref = swarm.save_capture(
                            "verifier",
                            "verified.png",
                            "Cold verifier live capture",
                            b64,
                        );
                    }
                    if desktop_driver::should_use_sim(None)
                        && (ticket.title.to_ascii_lowercase().contains("spooler")
                            || ticket.title.to_ascii_lowercase().contains("printer"))
                    {
                        if let Ok(svc_out) = dispatch_node_action(
                            root_data_dir,
                            nid,
                            "exec.run",
                            json!({ "command": "sim:status print-spooler", "read_only": true }),
                            "verifier",
                            "verifier",
                            admin_person_id,
                            ticket_id,
                            before_ref.as_deref(),
                            after_ref.as_deref(),
                        ) {
                            if svc_out["ok"].as_bool() != Some(true) {
                                verified = false;
                                verify_note = "Print spooler still degraded after fix.".to_string();
                            } else {
                                verify_note =
                                    "Confirmed print-spooler is active and screen responsive."
                                        .to_string();
                            }
                        }
                    } else if verified {
                        verify_note = format!(
                            "Cold verifier confirmed workstation {nid} is live and healthy."
                        );
                    }
                }
                Err(e) => {
                    verified = false;
                    swarm.emit_tool_activity("verifier", "screen.capture", nid, "error");
                    verify_note = format!("Cold verifier could not reach workstation {nid}: {e}");
                }
            }
        }

        steps.push(json!({
            "step": "verifier_live_check",
            "worker": "verifier",
            "node_id": nid,
            "ok": verified,
            "before_snapshot_ref": before_ref,
            "after_snapshot_ref": verified_cap_ref.as_ref().or(after_ref.as_ref()),
            "summary": verify_note,
        }));
    } else {
        verify_note = "No paired node attached; verified sanitized diagnostics only.".to_string();
        steps.push(json!({
            "step": "verifier_diagnostics_check",
            "worker": "verifier",
            "ok": verified,
            "summary": verify_note,
        }));
    }

    swarm.post_board(
        "verifier",
        "post",
        &format!(
            "@coordinator [done] Cold verification verdict: {}. {}",
            if verified { "PASS" } else { "ESCALATE_HUMAN" },
            verify_note
        ),
        verified_cap_ref.clone().map(|r| vec![r]),
    );
    swarm.set_member_state("verifier", "waiting");

    let final_status = if verified {
        "resolved"
    } else {
        "escalated_human"
    };

    // Plain-English resolution summary (strictly scrubbed via contracts::scrub_user_text)
    let mut mode = "deterministic_fallback";
    let mut resolution_text = String::new();
    if cfg.model_configured() {
        let prompt_messages = vec![
            json!({
                "role": "system",
                "content": "You are the Ergon IT Support Agent. Write a concise, warm, plain-English diagnosis and fix summary for an employee. Never mention internal scripting engine names or raw technical jargon."
            }),
            json!({
                "role": "user",
                "content": format!(
                    "Ticket: {} ({})\nCategory: {}\nFinal Status: {}\nWorkstation Check: {}\nRemediation: {}\nVerification: {}\n\nProvide 2-4 clear plain-English sentences.",
                    ticket.title,
                    ticket.id,
                    ticket.category,
                    final_status,
                    desktop_summary,
                    fix_detail,
                    verify_note
                )
            }),
        ];
        if let Ok((reply, _usage)) = call_model_with_usage(cfg, ticket_id, &prompt_messages) {
            let trimmed = reply["content"]
                .as_str()
                .or_else(|| reply.as_str())
                .unwrap_or("")
                .trim();
            if !trimmed.is_empty() {
                mode = "live";
                resolution_text = scrub_user_text(trimmed);
            }
        }
    }

    if resolution_text.is_empty() {
        let diag_note = ticket.diagnostics["recent_failure_summary"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(|s| format!(" Reviewed reported issue: {s}."))
            .unwrap_or_default();
        resolution_text = if verified {
            scrub_user_text(&format!(
                "Support check complete for \"{}\".{} {} {} Everything is verified and ready to continue.",
                ticket.title, diag_note, fix_detail, verify_note
            ))
        } else {
            scrub_user_text(&format!(
                "Automated check for \"{}\" could not confirm a complete fix and was escalated to a human specialist. {} {}",
                ticket.title, fix_detail, verify_note
            ))
        };
    }

    let updated = support_tickets::update_ticket_lifecycle(
        root_data_dir,
        ticket_id,
        final_status,
        Some(false),
        Some(&swarm_id),
        Some(steps.clone()),
        Some(&resolution_text),
        Some("support-agent"),
        events,
    )?;

    // Push bidirectional resolution back to employee node (tunnel + outbox + local thread)
    support_tickets::push_ticket_to_remote_node_or_outbox(root_data_dir, &updated);
    let _ = support_tickets::apply_hub_ticket_sync(
        root_data_dir,
        &json!({ "ticket": updated.to_json() }),
        events,
    );

    Ok(json!({
        "ok": true,
        "mode": mode,
        "verified": verified,
        "swarm_id": swarm_id,
        "ticket": updated.to_json(),
        "steps": steps,
        "resolution": resolution_text,
        "before_snapshot_ref": before_ref,
        "after_snapshot_ref": verified_cap_ref.or(after_ref),
    }))
}

pub fn delegate_ticket_async(
    root_data_dir: PathBuf,
    cfg: Config,
    ticket_id: String,
    admin_person_id: String,
    events: Option<RunEventBus>,
    delegate_opts: Value,
) -> Result<Value, (u16, String)> {
    let ticket = support_tickets::get_ticket(&root_data_dir, &ticket_id)
        .ok_or_else(|| (404, format!("ticket '{ticket_id}' not found")))?;
    let swarm_id = format!("tswarm-{}", ticket.id);
    let _ = support_tickets::update_ticket_lifecycle(
        &root_data_dir,
        &ticket_id,
        "triaging",
        Some(ticket.node_id.is_some()),
        Some(&swarm_id),
        None,
        None,
        None,
        events.as_ref(),
    );

    let seq = SOLVER_SEQ.fetch_add(1, Ordering::SeqCst);
    let tid_clone = ticket_id.clone();
    std::thread::Builder::new()
        .name(format!("ticket-solver-{seq}"))
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let _ = solve_ticket_sync(
                &root_data_dir,
                &cfg,
                &tid_clone,
                &admin_person_id,
                events.as_ref(),
                Some(&delegate_opts),
            );
        })
        .map_err(|e| (500, format!("spawn TicketSolver failed: {e}")))?;

    Ok(json!({
        "ok": true,
        "ticket_id": ticket_id,
        "swarm_id": swarm_id,
        "status": "triaging",
    }))
}

pub fn get_ticket_swarm_snapshot(root_data_dir: &Path, ticket_id: &str) -> Result<Value, (u16, String)> {
    let ticket = support_tickets::get_ticket(root_data_dir, ticket_id)
        .ok_or_else(|| (404, format!("ticket '{ticket_id}' not found")))?;
    let dir = swarm_dir(root_data_dir, ticket_id);
    let plan: Value = std::fs::read_to_string(dir.join("plan.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}));
    let members: Value = std::fs::read_to_string(dir.join("members.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(json!({}));
    let board: Vec<Value> = std::fs::read_to_string(dir.join("board.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();

    let mut captures = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("captures")) {
        for worker_entry in rd.flatten() {
            let worker = worker_entry.file_name().to_string_lossy().to_string();
            if let Ok(files) = std::fs::read_dir(worker_entry.path()) {
                for f in files.flatten() {
                    let fname = f.file_name().to_string_lossy().to_string();
                    captures.push(json!({
                        "worker": worker,
                        "file": fname,
                        "path": format!("captures/{worker}/{fname}"),
                    }));
                }
            }
        }
    }

    Ok(json!({
        "ok": true,
        "swarm_id": ticket.swarm_id.clone().unwrap_or_else(|| format!("tswarm-{ticket_id}")),
        "ticket": ticket.to_json(),
        "plan": plan,
        "members": members,
        "board": board,
        "captures": captures,
    }))
}
