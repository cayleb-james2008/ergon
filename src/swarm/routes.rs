//! HTTP/SSE API routes for `/api/swarms*` matching `docs/wire-contracts-v050.md`.

use crate::records::now_millis;
use crate::sse::RunEventBus;
use crate::swarm::board::{self, SwarmMeta};
use crate::swarm::scheduler::{self, SwarmHandle};
use crate::{AppState, Config, Person, PersonRuntime};
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct SwarmRouteRequest<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: &'a str,
    pub body: &'a [u8],
    pub if_match: Option<&'a str>,
}

#[derive(Clone, Debug)]
pub struct SwarmRouteResponse {
    pub status: u16,
    pub content_type: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl SwarmRouteResponse {
    pub fn json(status: u16, v: &Value) -> Self {
        Self::json_with_headers(status, v, Vec::new())
    }

    pub fn json_with_headers(
        status: u16,
        v: &Value,
        headers: Vec<(String, String)>,
    ) -> Self {
        Self {
            status,
            content_type: "application/json".to_string(),
            headers,
            body: serde_json::to_vec(v).unwrap_or_else(|_| b"{}".to_vec()),
        }
    }

    pub fn err(status: u16, msg: &str) -> Self {
        Self::json(status, &json!({ "ok": false, "error": msg }))
    }

    pub fn json_value(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    pub fn write_http<W: Write>(&self, stream: &mut W) -> std::io::Result<()> {
        let reason = match self.status {
            200 => "OK",
            201 => "Created",
            202 => "Accepted",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            409 => "Conflict",
            413 => "Content Too Large",
            500 => "Internal Server Error",
            _ => "OK",
        };
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
            self.status,
            reason,
            self.content_type,
            self.body.len()
        );
        if self.content_type.starts_with("application/json") {
            head.push_str("Cache-Control: no-store\r\n");
        }
        for (k, v) in &self.headers {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
        head.push_str("\r\n");
        stream.write_all(head.as_bytes())?;
        stream.write_all(&self.body)?;
        stream.flush()
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if percent_decode(k) == key {
            return Some(percent_decode(v));
        }
    }
    None
}

fn swarm_summary_from_dir(swarm_dir: &Path, fallback_id: &str) -> Option<Value> {
    if !swarm_dir.exists() {
        return None;
    }
    let meta = board::load_meta(swarm_dir).unwrap_or_else(|| SwarmMeta {
        swarm_id: fallback_id.to_string(),
        title: fallback_id.to_string(),
        person_id: "default".to_string(),
        ticket_id: None,
        status: "active".to_string(),
        head_seq: 0,
        created_ms: 0,
        updated_ms: 0,
    });
    let members = board::load_members(swarm_dir);
    let plan = board::load_plan(swarm_dir);
    let total_workers = members
        .iter()
        .filter(|(n, m)| *n != "coordinator" && m.state != "killed")
        .count();
    let working_workers = members
        .iter()
        .filter(|(n, m)| *n != "coordinator" && m.state == "working")
        .count();
    let mut out = meta.to_json();
    out["member_count"] = json!(total_workers);
    out["working_count"] = json!(working_workers);
    out["plan_version"] = json!(plan.version);
    Some(out)
}

struct ResolvedSwarmDir {
    dir: PathBuf,
    swarm_id: String,
    ticket_id: Option<String>,
}

fn resolve_existing_swarm_dir(
    person_cfg: &Config,
    root_data_dir: &Path,
    swarm_id: &str,
    query: &str,
    company: bool,
) -> Result<Option<ResolvedSwarmDir>, (u16, String)> {
    if let Some(tid) = query_param(query, "ticket_id")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && company)
    {
        let dir = board::ticket_swarm_dir(root_data_dir, &tid).map_err(|e| (400, e))?;
        if dir.exists() {
            return Ok(Some(ResolvedSwarmDir {
                dir,
                swarm_id: swarm_id.to_string(),
                ticket_id: Some(tid),
            }));
        }
        return Ok(None);
    }

    let clean_id = board::validate_safe_id(swarm_id, "swarm_id").map_err(|e| (400, e))?;
    let p_dir = board::person_swarm_dir(&person_cfg.data_dir, &clean_id).map_err(|e| (400, e))?;
    if p_dir.exists() {
        return Ok(Some(ResolvedSwarmDir {
            dir: p_dir,
            swarm_id: clean_id,
            ticket_id: None,
        }));
    }
    if let Some(tid) = clean_id.strip_prefix("ticket-").filter(|_| company).map(str::to_string) {
        if let Ok(t_dir) = board::ticket_swarm_dir(root_data_dir, &tid) {
            if t_dir.exists() {
                return Ok(Some(ResolvedSwarmDir {
                    dir: t_dir,
                    swarm_id: clean_id,
                    ticket_id: Some(tid),
                }));
            }
        }
    }
    #[cfg(feature = "management")]
    if company && std::env::var("ERGON_MODE").ok().as_deref() == Some("manager") {
        let root_sw = board::person_swarm_dir(root_data_dir, &clean_id);
        if let Ok(d) = root_sw {
            if d.exists() {
                return Ok(Some(ResolvedSwarmDir {
                    dir: d,
                    swarm_id: clean_id,
                    ticket_id: None,
                }));
            }
        }
        let people_dir = root_data_dir.join("people");
        if let Ok(ppl) = std::fs::read_dir(&people_dir) {
            for entry in ppl.flatten() {
                if let Ok(d) = board::person_swarm_dir(&entry.path(), &clean_id) {
                    if d.exists() {
                        return Ok(Some(ResolvedSwarmDir {
                            dir: d,
                            swarm_id: clean_id,
                            ticket_id: None,
                        }));
                    }
                }
            }
        }
    }
    Ok(None)
}

fn open_existing_handle(
    person_cfg: &Config,
    root_data_dir: &Path,
    person_id: &str,
    events: Option<&RunEventBus>,
    swarm_id: &str,
    query: &str,
) -> Result<Arc<SwarmHandle>, (u16, String)> {
    let Some(resolved) =
        resolve_existing_swarm_dir(
        person_cfg,
        root_data_dir,
        swarm_id,
        query,
        crate::auth::manages_company(root_data_dir, person_id),
    )?
    else {
        return Err((404, format!("swarm '{swarm_id}' not found")));
    };
    scheduler::open_or_create_swarm(
        &resolved.dir,
        &resolved.swarm_id,
        "",
        person_id,
        resolved.ticket_id.as_deref(),
        person_cfg,
        root_data_dir,
        events.cloned(),
        None,
    )
    .map_err(|e| (500, e))
}

fn parse_json_body(body: &[u8]) -> Result<Value, SwarmRouteResponse> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    serde_json::from_slice(body)
        .map_err(|_| SwarmRouteResponse::err(400, "request body is not valid JSON"))
}

fn new_swarm_id() -> String {
    let ms = now_millis();
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    format!("sw-{ms}-{n}")
}

/// Pure transport-agnostic dispatcher for `/api/swarms*`.
/// Returns `None` if `req.path` is not an `/api/swarms` route.
pub fn dispatch_swarm_route(
    person_cfg: &Config,
    root_data_dir: &Path,
    person_id: &str,
    events: Option<&RunEventBus>,
    req: &SwarmRouteRequest<'_>,
) -> Option<SwarmRouteResponse> {
    let path = req.path;
    if path != "/api/swarms" && !path.starts_with("/api/swarms/") {
        return None;
    }

    if req.method == "GET" && path == "/api/swarms" {
        let mut swarms = Vec::new();
        let root = board::person_swarms_dir(&person_cfg.data_dir);
        if let Ok(entries) = std::fs::read_dir(&root) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let id = entry.file_name().to_string_lossy().into_owned();
                    if let Some(sum) = swarm_summary_from_dir(&p, &id) {
                        swarms.push(sum);
                    }
                }
            }
        }
        if query_param(req.query, "include_tickets").as_deref() == Some("1")
            && crate::auth::manages_company(root_data_dir, person_id)
        {
            let t_root = root_data_dir.join("management").join("tickets");
            if let Ok(entries) = std::fs::read_dir(&t_root) {
                for entry in entries.flatten() {
                    let tid = entry.file_name().to_string_lossy().into_owned();
                    let sw_dir = entry.path().join("swarm");
                    if let Some(sum) = swarm_summary_from_dir(&sw_dir, &format!("ticket-{tid}")) {
                        swarms.push(sum);
                    }
                }
            }
        }
        swarms.sort_by(|a, b| {
            let ta = a["updated_ms"].as_u64().unwrap_or(0);
            let tb = b["updated_ms"].as_u64().unwrap_or(0);
            tb.cmp(&ta)
        });
        return Some(SwarmRouteResponse::json(
            200,
            &json!({ "ok": true, "swarms": swarms }),
        ));
    }

    if req.method == "POST" && path == "/api/swarms" {
        let parsed = match parse_json_body(req.body) {
            Ok(v) => v,
            Err(r) => return Some(r),
        };
        let ticket_id = parsed["ticket_id"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let swarm_id = parsed["swarm_id"]
            .as_str()
            .or_else(|| parsed["id"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if let Some(ref tid) = ticket_id {
                    format!("ticket-{tid}")
                } else {
                    new_swarm_id()
                }
            });
        if ticket_id.is_some() && !crate::auth::manages_company(root_data_dir, person_id) {
            return Some(SwarmRouteResponse::err(
                403,
                "support ticket boards are for an administrator",
            ));
        }
        let dir = if let Some(ref tid) = ticket_id {
            match board::ticket_swarm_dir(root_data_dir, tid) {
                Ok(d) => d,
                Err(e) => return Some(SwarmRouteResponse::err(400, &e)),
            }
        } else {
            match board::person_swarm_dir(&person_cfg.data_dir, &swarm_id) {
                Ok(d) => d,
                Err(e) => return Some(SwarmRouteResponse::err(400, &e)),
            }
        };
        let title = parsed["title"].as_str().unwrap_or(&swarm_id);
        let handle = match scheduler::open_or_create_swarm(
            &dir,
            &swarm_id,
            title,
            person_id,
            ticket_id.as_deref(),
            person_cfg,
            root_data_dir,
            events.cloned(),
            None,
        ) {
            Ok(h) => h,
            Err(e) => return Some(SwarmRouteResponse::err(500, &e)),
        };

        if let Some(plan_val) = parsed.get("plan").filter(|v| v.is_object()) {
            if let Ok(updated) = board::update_plan_cas(&handle.swarm_dir, None, plan_val) {
                {
                    let mut st = handle.lock_state();
                    st.plan = updated.clone();
                }
                if let Some(bus) = events {
                    bus.publish(
                        "swarm_plan_updated",
                        person_id,
                        &swarm_id,
                        "main",
                        json!({
                            "swarm_id": swarm_id,
                            "version": updated.version,
                            "goal": { "title": updated.goal.title, "line": updated.goal.line },
                            "tasks": updated.tasks,
                            "threads": updated.to_json()["threads"],
                        }),
                    );
                }
            }
        }

        if let Some(workers) = parsed["workers"].as_array() {
            for w in workers {
                if let (Some(w_name), Some(w_brief)) = (w["name"].as_str(), w["brief"].as_str()) {
                    let chs: Option<Vec<String>> = w["channels"].as_array().map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    });
                    let _ = handle.add_workers(
                        "coordinator",
                        w_name,
                        w_brief,
                        w["fork"].as_str(),
                        w["workspace"].as_str(),
                        chs.as_deref(),
                        w["n"].as_u64().map(|v| v as usize),
                        None,
                        w["model"].as_str(),
                        w.get("capability_scope").cloned(),
                        w["remote_node_id"].as_str(),
                        w["role"].as_str(),
                    );
                }
            }
        }

        let summary = swarm_summary_from_dir(&handle.swarm_dir, &swarm_id)
            .unwrap_or_else(|| json!({ "swarm_id": swarm_id, "title": title }));
        return Some(SwarmRouteResponse::json(
            201,
            &json!({ "ok": true, "swarm": summary }),
        ));
    }

    let rest = path.trim_start_matches("/api/swarms/");
    let segments: Vec<String> = rest.split('/').map(percent_decode).collect();
    if segments.is_empty() || segments[0].is_empty() {
        return Some(SwarmRouteResponse::err(404, "swarm route not found"));
    }
    let swarm_id = &segments[0];

    // GET /api/swarms/:id/captures/:worker/:file
    if req.method == "GET" && segments.len() == 4 && segments[1] == "captures" {
        let Some(resolved) =
            (match resolve_existing_swarm_dir(
                person_cfg,
                root_data_dir,
                swarm_id,
                req.query,
                crate::auth::manages_company(root_data_dir, person_id),
            ) {
                Ok(v) => v,
                Err((st, msg)) => return Some(SwarmRouteResponse::err(st, &msg)),
            })
        else {
            return Some(SwarmRouteResponse::err(404, "swarm not found"));
        };
        return Some(
            match board::read_capture_bytes(&resolved.dir, &segments[2], &segments[3]) {
                Ok((mime, bytes)) => SwarmRouteResponse {
                    status: 200,
                    content_type: mime.to_string(),
                    headers: vec![("Cache-Control".to_string(), "private, max-age=300".to_string())],
                    body: bytes,
                },
                Err((st, msg)) => SwarmRouteResponse::err(st, &msg),
            },
        );
    }

    let handle = match open_existing_handle(
        person_cfg,
        root_data_dir,
        person_id,
        events,
        swarm_id,
        req.query,
    ) {
        Ok(h) => h,
        Err((st, msg)) => return Some(SwarmRouteResponse::err(st, &msg)),
    };

    match (req.method, segments.len()) {
        // GET /api/swarms/:id
        ("GET", 1) => {
            let st = handle.lock_state();
            let members: serde_json::Map<String, Value> = st
                .members
                .iter()
                .map(|(k, m)| (k.clone(), m.to_json()))
                .collect();
            let board_vals: Vec<Value> = st.board.iter().map(|m| m.to_json()).collect();
            let mut captures = Vec::new();
            for m in &st.board {
                for c in &m.captures {
                    captures.push(c.to_json());
                }
            }
            let channels: Vec<Value> =
                st.channels.channels.values().map(|c| c.to_json()).collect();
            Some(SwarmRouteResponse::json(
                200,
                &json!({
                    "ok": true,
                    "attention": scheduler::attention(&st),
                    "swarm": st.meta.to_json(),
                    "plan": st.plan.to_json(),
                    "members": Value::Object(members),
                    "board": board_vals,
                    "captures": captures,
                    "channels": channels,
                }),
            ))
        }
        // GET /api/swarms/:id/delta?since=N
        ("GET", 2) if segments[1] == "delta" => {
            let since = query_param(req.query, "since")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            let ch_filter = query_param(req.query, "channel");
            let st = handle.lock_state();
            let messages: Vec<Value> = st
                .board
                .iter()
                .filter(|m| {
                    m.seq > since
                        && ch_filter
                            .as_deref()
                            .is_none_or(|c| c == "*" || m.channel == c)
                })
                .map(|m| m.to_json())
                .collect();
            let members: serde_json::Map<String, Value> = st
                .members
                .iter()
                .map(|(k, m)| (k.clone(), m.to_json()))
                .collect();
            let mut captures = Vec::new();
            for m in st.board.iter().filter(|m| m.seq > since) {
                for c in &m.captures {
                    captures.push(c.to_json());
                }
            }
            let channels: Vec<Value> =
                st.channels.channels.values().map(|c| c.to_json()).collect();
            Some(SwarmRouteResponse::json(
                200,
                &json!({
                    "ok": true,
                    "attention": scheduler::attention(&st),
                    "head": st.meta.head_seq,
                    "messages": messages,
                    "members": Value::Object(members),
                    "plan": st.plan.to_json(),
                    "captures": captures,
                    "channels": channels,
                }),
            ))
        }
        // POST /api/swarms/:id/plan
        ("POST", 2) if segments[1] == "plan" => {
            let parsed = match parse_json_body(req.body) {
                Ok(v) => v,
                Err(r) => return Some(r),
            };
            let if_match_ver = match board::parse_if_match_version(req.if_match) {
                Ok(v) => v.or_else(|| parsed["expected_version"].as_u64()),
                Err(e) => return Some(SwarmRouteResponse::err(400, &e)),
            };
            match board::update_plan_cas(&handle.swarm_dir, if_match_ver, &parsed) {
                Ok(plan) => {
                    {
                        let mut st = handle.lock_state();
                        st.plan = plan.clone();
                    }
                    if let Some(bus) = events {
                        let pj = plan.to_json();
                        bus.publish(
                            "swarm_plan_updated",
                            person_id,
                            swarm_id,
                            "main",
                            json!({
                                "swarm_id": swarm_id,
                                "version": plan.version,
                                "goal": pj["goal"],
                                "tasks": pj["tasks"],
                                "threads": pj["threads"],
                            }),
                        );
                    }
                    let etag = format!("\"{}\"", plan.version);
                    Some(SwarmRouteResponse::json_with_headers(
                        200,
                        &json!({ "ok": true, "plan": plan.to_json() }),
                        vec![("ETag".to_string(), etag)],
                    ))
                }
                Err((status, msg)) => Some(SwarmRouteResponse::err(status, &msg)),
            }
        }
        // POST /api/swarms/:id/message
        ("POST", 2) if segments[1] == "message" => {
            let parsed = match parse_json_body(req.body) {
                Ok(v) => v,
                Err(r) => return Some(r),
            };
            let agent = parsed["agent"]
                .as_str()
                .or_else(|| parsed["from"].as_str())
                .unwrap_or("coordinator");
            let channel = parsed["channel"].as_str();
            let kind = parsed["kind"].as_str().unwrap_or("post");
            let text = parsed["text"]
                .as_str()
                .or_else(|| parsed["message"].as_str())
                .unwrap_or("");
            match handle.post_message(agent, channel, kind, text) {
                Ok(msg) => Some(SwarmRouteResponse::json(
                    201,
                    &json!({ "ok": true, "message": msg.to_json() }),
                )),
                Err(e) => Some(SwarmRouteResponse::err(400, &e)),
            }
        }
        // POST /api/swarms/:id/workers/:name/model
        ("POST", 4) if segments[1] == "workers" && segments[3] == "model" => {
            let parsed = match parse_json_body(req.body) {
                Ok(v) => v,
                Err(r) => return Some(r),
            };
            let caller = parsed["caller"].as_str().unwrap_or("coordinator");
            let model = parsed["model"].as_str();
            match handle.switch_model(caller, Some(&segments[2]), model) {
                Ok(m) => Some(SwarmRouteResponse::json(
                    200,
                    &json!({ "ok": true, "member": m.to_json() }),
                )),
                Err((st, msg)) => Some(SwarmRouteResponse::err(st, &msg)),
            }
        }
        // POST /api/swarms/:id/kill
        ("POST", 2) if segments[1] == "kill" => {
            let parsed = match parse_json_body(req.body) {
                Ok(v) => v,
                Err(r) => return Some(r),
            };
            if let Some(worker_name) = parsed["name"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let caller = parsed["caller"].as_str().unwrap_or("coordinator");
                match handle.kill_worker(caller, worker_name) {
                    Ok(v) => Some(SwarmRouteResponse::json(200, &v)),
                    Err((st, msg)) => Some(SwarmRouteResponse::err(st, &msg)),
                }
            } else {
                match handle.kill_swarm() {
                    Ok(meta) => Some(SwarmRouteResponse::json(
                        200,
                        &json!({ "ok": true, "swarm": meta.to_json() }),
                    )),
                    Err(e) => Some(SwarmRouteResponse::err(500, &e)),
                }
            }
        }
        _ => Some(SwarmRouteResponse::err(404, "swarm route not found")),
    }
}

/// Public server-wireable HTTP handler matching Ergon's `try_route_*` pattern.
#[allow(clippy::too_many_arguments)]
pub fn try_route_swarm<W: Write>(
    stream: &mut W,
    state: &AppState,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
    if_match: Option<&str>,
    person: &Person,
    runtime: &PersonRuntime,
) -> Option<std::io::Result<()>> {
    let req = SwarmRouteRequest {
        method,
        path,
        query,
        body,
        if_match,
    };
    let resp = dispatch_swarm_route(
        &runtime.cfg,
        &state.cfg.data_dir,
        &person.id,
        Some(&state.events),
        &req,
    )?;
    Some(resp.write_http(stream))
}
