use super::*;
use std::time::Duration;

struct ServerTunnelIo<'a>(&'a mut ConnStream);

impl Read for ServerTunnelIo<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for ServerTunnelIo<'_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl crate::remote_tunnel::TunnelIo for ServerTunnelIo<'_> {
    fn set_tunnel_read_timeout(&self, dur: Option<Duration>) {
        let _ = self.0.tcp().set_read_timeout(dur);
    }
}

fn is_manage_admin(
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

fn promotions_path(root_data_dir: &Path) -> PathBuf {
    root_data_dir.join("company").join("library_promotions.json")
}

fn load_promotions_json(root_data_dir: &Path) -> Value {
    std::fs::read_to_string(promotions_path(root_data_dir))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| v["promotions"].is_array())
        .unwrap_or_else(|| json!({ "promotions": [] }))
}

fn save_promotions_json(root_data_dir: &Path, val: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(val)
        .map_err(|e| format!("serialize library_promotions: {e}"))?;
    crate::tools::atomic_write_bytes_with_mode(&promotions_path(root_data_dir), &bytes, Some(0o600))
        .map_err(|e| format!("save library_promotions: {e}"))
}

/// Routes Management App (`/api/management/*`) and Reverse Tunnel WebSocket (`/api/tunnel/ws`).
#[allow(clippy::too_many_arguments)]
pub fn try_route_manage(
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
        ("GET", "/api/tunnel/ws") => {
            KEEP_ALIVE_CONN.set(false);
            let node_id = req
                .node_id
                .clone()
                .or_else(|| query_param(&req.query, "node_id"))
                .or_else(|| req.api_token.clone())
                .unwrap_or_default();
            let ts_str = req
                .hook_timestamp
                .clone()
                .or_else(|| query_param(&req.query, "ts"))
                .unwrap_or_default();
            let nonce = req
                .hook_delivery
                .clone()
                .or_else(|| query_param(&req.query, "nonce"))
                .unwrap_or_default();
            let sig = req
                .hook_signature
                .clone()
                .or_else(|| query_param(&req.query, "sig"))
                .unwrap_or_default();
            let ws_key = req
                .sec_websocket_key
                .clone()
                .or_else(|| query_param(&req.query, "ws_key"))
                .or_else(|| req.hook_delivery.clone())
                .unwrap_or_else(|| "dGhlIHNhbXBsZSBub25jZQ==".to_string());
            let e2ee_pub = req
                .e2ee_pub
                .clone()
                .or_else(|| query_param(&req.query, "e2ee_pub"));

            match crate::remote_tunnel::verify_node_ws_auth(
                &root_cfg.data_dir,
                &node_id,
                &ts_str,
                &nonce,
                &sig,
            ) {
                Ok(node) => crate::remote_tunnel::upgrade_and_serve_tunnel_io(
                    ServerTunnelIo(stream),
                    &ws_key,
                    root_cfg.data_dir.clone(),
                    node,
                    Some(state.events.clone()),
                    e2ee_pub.as_deref(),
                ),
                Err(msg) => respond_err(stream, 401, &msg),
            }
        }
        ("GET", "/api/management/nodes") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management nodes",
                ));
            }
            let nodes: Vec<Value> = desktop_control::list_nodes_for(&root_cfg.data_dir, &person.id, true)
                .into_iter()
                .map(|n| {
                    let mut v = n.to_json();
                    if let Some(live) = crate::remote_tunnel::connected_node_summary(&n.id) {
                        v["remote_active"] = live["remote_active"].clone();
                        v["lease_holder"] = live["lease_holder"].clone();
                        v["latency_ms"] = live["latency_ms"].clone();
                        v["status"] = json!("online");
                    }
                    v
                })
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "nodes": nodes }))
        }
        ("GET", "/api/management/tickets") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management tickets",
                ));
            }
            let tickets: Vec<Value> =
                support_tickets::list_tickets(&root_cfg.data_dir, &person.id, true)
                    .into_iter()
                    .map(|t| t.to_json())
                    .collect();
            respond_json(stream, 200, &json!({ "ok": true, "tickets": tickets }))
        }
        ("POST", path)
            if path.starts_with("/api/management/tickets/") && path.ends_with("/delegate") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to delegate tickets",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/delegate"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                serde_json::from_slice(&req.body).unwrap_or(json!({}))
            };
            let eff_cfg = effective_cfg(state, runtime);
            if parsed["sync"].as_bool() == Some(true) {
                match crate::ticket_solver::solve_ticket_sync(
                    &root_cfg.data_dir,
                    &eff_cfg,
                    ticket_id,
                    &person.id,
                    Some(&state.events),
                    Some(&parsed),
                ) {
                    Ok(res) => respond_json(stream, 200, &res),
                    Err((status, msg)) => respond_err(stream, status, &msg),
                }
            } else {
                match crate::ticket_solver::delegate_ticket_async(
                    root_cfg.data_dir.clone(),
                    eff_cfg,
                    ticket_id.to_string(),
                    person.id.clone(),
                    Some(state.events.clone()),
                    parsed,
                ) {
                    Ok(res) => respond_json(stream, 202, &res),
                    Err((status, msg)) => respond_err(stream, status, &msg),
                }
            }
        }
        ("GET", path)
            if path.starts_with("/api/management/tickets/") && path.ends_with("/swarm") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view ticket solver swarm",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/swarm"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            match crate::ticket_solver::get_ticket_swarm_snapshot(&root_cfg.data_dir, ticket_id) {
                Ok(snap) => respond_json(stream, 200, &snap),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", path)
            if path.starts_with("/api/management/tickets/") && path.contains("/swarm/captures/") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view solver captures",
                ));
            }
            let rest = path.trim_start_matches("/api/management/tickets/");
            let Some((ticket_id, cap_rel)) = rest.split_once("/swarm/captures/") else {
                return Some(respond_err(stream, 404, "capture not found"));
            };
            let Some((worker, file)) = cap_rel.split_once('/') else {
                return Some(respond_err(stream, 404, "capture not found"));
            };
            if ticket_id.contains("..")
                || worker.contains("..")
                || file.contains("..")
                || worker.contains('/')
                || file.contains('/')
            {
                return Some(respond_err(stream, 400, "invalid capture path"));
            }
            let cap_path = crate::ticket_solver::swarm_dir(&root_cfg.data_dir, ticket_id)
                .join("captures")
                .join(worker)
                .join(file);
            match std::fs::read(&cap_path) {
                Ok(bytes) => respond_bytes(stream, 200, "image/png", &bytes, &[]),
                Err(_) => respond_err(stream, 404, "capture not found"),
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/nodes/") && path.ends_with("/action") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to run remote node actions",
                ));
            }
            let node_id = path
                .strip_prefix("/api/management/nodes/")
                .and_then(|s| s.strip_suffix("/action"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(action) = parsed["action"]
                .as_str()
                .or_else(|| parsed["method"].as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return Some(respond_err(stream, 400, "action or method is required"));
            };

            if crate::remote_tunnel::is_node_connected(node_id) {
                let rpc_method = match action {
                    "screenshot" | "view_screen" => "screen.capture",
                    "list_windows" | "a11y_tree" => "a11y.tree",
                    "status" => "session.status",
                    other => other,
                };
                let rpc_params = if parsed["params"].is_object() {
                    parsed["params"].clone()
                } else {
                    parsed.clone()
                };
                match crate::remote_tunnel::rpc_call(
                    &root_cfg.data_dir,
                    node_id,
                    rpc_method,
                    rpc_params,
                    &person.id,
                    "admin",
                    parsed["ticket_id"].as_str(),
                    12_000,
                    None,
                    None,
                ) {
                    Ok(result) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "node_id": node_id,
                            "action": action,
                            "via": "remote_tunnel",
                            "result": result,
                        }),
                    ),
                    Err(e) => respond_err(stream, 502, &e),
                }
            } else {
                match desktop_control::execute_desktop_action(
                    &root_cfg.data_dir,
                    &person.id,
                    true,
                    Some(node_id),
                    action,
                    &parsed,
                ) {
                    Ok(out) => respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "node_id": out.node_id,
                            "owner_person_id": out.owner_person_id,
                            "action": out.action,
                            "is_admin_remote": out.is_admin_remote,
                            "audit_seq": out.audit_seq,
                            "via": "local_driver",
                            "result": out.result,
                        }),
                    ),
                    Err(e) => respond_err(stream, e.status_code(), e.message()),
                }
            }
        }
        ("POST", path)
            if path.starts_with("/api/management/nodes/") && path.ends_with("/disconnect") =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to disconnect nodes",
                ));
            }
            let node_id = path
                .strip_prefix("/api/management/nodes/")
                .and_then(|s| s.strip_suffix("/disconnect"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let res = crate::remote_tunnel::disconnect_node_emergency(
                &root_cfg.data_dir,
                node_id,
                &person.id,
                Some(&state.events),
            );
            respond_json(stream, 200, &res)
        }
        ("GET", "/api/management/audit") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management audit log",
                ));
            }
            respond_json(
                stream,
                200,
                &desktop_control::get_sessions_and_audit(&root_cfg.data_dir),
            )
        }
        ("GET", "/api/management/promotions") => {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view library promotions",
                ));
            }
            let mut v = load_promotions_json(&root_cfg.data_dir);
            v["ok"] = json!(true);
            respond_json(stream, 200, &v)
        }
        ("POST", path)
            if path.starts_with("/api/management/promotions/")
                && (path.ends_with("/approve") || path.ends_with("/reject")) =>
        {
            if !is_manage_admin(state, req, person, principal, auth_enforced) {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to decide library promotions",
                ));
            }
            let approve = path.ends_with("/approve");
            let suffix = if approve { "/approve" } else { "/reject" };
            let promo_id = path
                .strip_prefix("/api/management/promotions/")
                .and_then(|s| s.strip_suffix(suffix))
                .unwrap_or("")
                .trim();
            if promo_id.is_empty() {
                return Some(respond_err(stream, 400, "promotion id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            let mut promos_doc = load_promotions_json(&root_cfg.data_dir);
            let Some(arr) = promos_doc["promotions"].as_array_mut() else {
                return Some(respond_err(stream, 404, "promotion not found"));
            };
            let Some(promo) = arr
                .iter_mut()
                .find(|p| p["id"].as_str() == Some(promo_id))
            else {
                return Some(respond_err(stream, 404, "promotion not found"));
            };
            let item_id = promo["item_id"].as_str().unwrap_or("").to_string();
            let author = promo["author_person_id"]
                .as_str()
                .or_else(|| promo["author"].as_str())
                .unwrap_or(&person.id)
                .to_string();
            let kind = promo["kind"].as_str().unwrap_or("skill").to_string();
            let desc = promo["description"].as_str().unwrap_or("").to_string();
            let content = promo["source"]
                .as_str()
                .or_else(|| promo["content"].as_str())
                .unwrap_or("")
                .to_string();
            let extra_tests = promo["tests"].as_array().cloned();
            let params: Vec<String> = promo["params"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let now_ms = records::now_millis();
            let new_status = if approve { "approved" } else { "rejected" };
            promo["status"] = json!(new_status);
            promo["decided_by"] = json!(person.id);
            promo["decided_ms"] = json!(now_ms);
            promo["resolved_by"] = json!(person.id);
            promo["resolved_ms"] = json!(now_ms);
            if let Some(reason) = parsed["reason"].as_str() {
                promo["reason"] = json!(reason);
            }
            let promo_copy = promo.clone();
            if let Err(e) = save_promotions_json(&root_cfg.data_dir, &promos_doc) {
                return Some(respond_err(stream, 500, &e));
            }

            let mut promoted_version = 1u32;
            if approve && !item_id.is_empty() && !content.is_empty() {
                let mut lib = state.library.lock().unwrap();
                if let Some(existing) = lib.get(&item_id) {
                    let next_ver = existing.version + 1;
                    if lib
                        .update_item_for_evolution(&item_id, &content, next_ver, None)
                        .is_ok()
                    {
                        promoted_version = next_ver;
                        let desc_opt = (!desc.trim().is_empty()).then_some(desc.as_str());
                        let _ = lib.update_item_meta(&item_id, desc_opt, extra_tests);
                        lib.save(&root_cfg.data_dir);
                    }
                } else {
                    let res = match kind.as_str() {
                        "tool" => lib.publish_tool(
                            &item_id,
                            &desc,
                            params,
                            content,
                            extra_tests.unwrap_or_default(),
                            Value::Null,
                            &author,
                        ),
                        _ => lib.publish_skill(&item_id, &desc, params, content, &author),
                    };
                    if let Ok(item) = res {
                        promoted_version = item.version;
                        lib.save(&root_cfg.data_dir);
                    }
                }
            }

            state.events.publish(
                "harness_updated",
                &author,
                "",
                "",
                json!({
                    "person_id": author,
                    "scope": if approve { "company" } else { "promotion_rejected" },
                    "item_id": item_id,
                    "version": promoted_version,
                    "summary": format!("Promotion {} {}", promo_id, new_status),
                    "rolled_back": false,
                }),
            );

            respond_json(
                stream,
                200,
                &json!({
                    "ok": true,
                    "promotion": promo_copy,
                    "status": new_status,
                }),
            )
        }
        _ => return None,
    })
}
