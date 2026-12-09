use super::*;

pub(super) fn admin_local_or_auth(
    state: &AppState,
    req: &Request,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> bool {
    if auth_enforced {
        principal.is_some_and(|p| p.role.is_admin())
    } else {
        state.gate_token.is_none() && host_allowed(req.host.as_deref().unwrap_or(""), &[])
    }
}

fn personal_config_json(state: &AppState, runtime: &PersonRuntime) -> Value {
    let eff = effective_cfg(state, runtime);
    let company = state.model_cfg.lock().unwrap().clone();
    let company_configured =
        crate::model_configured_for(&company.model_base_url, company.api_key.is_some());
    let ov = load_person_model_override(&runtime.cfg.data_dir);
    let (has_personal_key, personal_base_url, personal_model_id, using_personal) = match ov {
        Some(ref o) => (
            o.api_key.is_some(),
            o.model_base_url.clone(),
            o.model_id.clone(),
            o.api_key.is_some() || o.model_base_url.is_some() || o.model_id.is_some(),
        ),
        None => (false, None, None, false),
    };
    json!({
        "has_personal_key": has_personal_key,
        "personal_base_url": personal_base_url,
        "personal_model_id": personal_model_id,
        "using_personal": using_personal,
        "effective_base_url": eff.model_base_url,
        "effective_model_id": eff.model_id,
        "effective_configured": eff.model_configured(),
        "company_configured": company_configured,
        "company_base_url": company.model_base_url,
        "company_model_id": company.model_id,
    })
}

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
    fn set_tunnel_read_timeout(&self, dur: Option<std::time::Duration>) {
        let _ = self.0.tcp().set_read_timeout(dur);
    }
}

fn desktop_pair_rate_allowed(client: Option<std::net::IpAddr>) -> bool {
    static ATTEMPTS: Mutex<Option<HashMap<String, Vec<u64>>>> = Mutex::new(None);
    let key = client
        .map(|c| c.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let now = records::now_millis();
    let cutoff = now.saturating_sub(60_000);
    let mut guard = ATTEMPTS.lock().unwrap_or_else(|p| p.into_inner());
    let map = guard.get_or_insert_with(HashMap::new);
    if map.len() > 2048 {
        map.retain(|_, ts| ts.iter().any(|&t| t >= cutoff));
    }
    let entry = map.entry(key).or_default();
    entry.retain(|&t| t >= cutoff);
    if entry.len() >= 10 {
        return false;
    }
    entry.push(now);
    true
}

/// Fresh, network-reachable install: the first Admin may only be created by someone
/// who can read the server log / data volume (a code), unless they are at the machine
/// itself (the real TCP peer is loopback and nothing was forwarded by a proxy) or the
/// Admin is bootstrapped from ERGON_ADMIN_USER.
fn setup_code_required(state: &AppState, req: &Request) -> bool {
    if state.auth.has_users() || !state.network_exposed {
        return false;
    }
    !direct_local_request(req)
}

/// Routes UI pages, auth/OIDC/RBAC, server status/config, updates, people, library/suite, and security.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_route_system(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    runtime: &Arc<PersonRuntime>,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
    client_ip: Option<std::net::IpAddr>,
) -> Option<std::io::Result<()>> {
    let root_cfg = &state.cfg;
    let tls_enabled = effective_https(state, req);
    let req_origin = effective_origin(state, req);
    let max_age_secs = std::env::var("ERGON_SESSION_TTL_SECS")
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(12 * 3600)
        .clamp(300, 30 * 86_400);
    Some(match (req.method.as_str(), req.path.as_str()) {
        #[cfg(feature = "management")]
        ("GET" | "HEAD", "/" | "/phone" | "/manage") => {
            serve_page(stream, state, req, person, ui::index_html(), auth_enforced)
        }
        #[cfg(not(feature = "management"))]
        ("GET" | "HEAD", "/" | "/phone") => {
            serve_page(stream, state, req, person, ui::index_html(), auth_enforced)
        }
        ("GET" | "HEAD", path) if path.starts_with("/chunks/") => serve_chunk(stream, req, path),
        ("GET" | "HEAD", path) if crate::phone::asset(path).is_some() => {
            let (mime, bytes) = crate::phone::asset(path).unwrap_or(("text/plain", b""));
            let cache = if mime == "image/png" { "public, max-age=86400" } else { "no-cache" };
            respond_bytes_inner(stream, 200, mime, bytes, &[("Cache-Control", cache.to_string())], req.method == "HEAD")
        }
        ("GET" | "HEAD", "/api/health") => {
            let mode = if cfg!(feature = "management")
                && std::env::var("ERGON_MODE").ok().as_deref() == Some("manager")
            {
                "manager"
            } else {
                "employee"
            };
            let body = json!({
                "ok": true,
                "name": "ergon",
                "version": env!("CARGO_PKG_VERSION"),
                "mode": mode,
                "management_compiled": cfg!(feature = "management"),
                "auth_required": auth_enforced,
                "needs_setup": !state.auth.has_users(),
                "setup_code_required": setup_code_required(state, req),
                "oidc_enabled": state.auth.oidc_enabled(),
                "tls": tls_enabled,
                "public_url": state.public_url,
            })
            .to_string();
            if req.method == "HEAD" {
                respond_head(stream, 200, "application/json", body.len(), &[])
            } else {
                respond_bytes(stream, 200, "application/json", body.as_bytes(), &[])
            }
        }
        ("GET", "/api/auth/me") => respond_json(
            stream,
            200,
            &json!({
                "authenticated": principal.is_some(),
                "auth_required": auth_enforced,
                "needs_setup": !state.auth.has_users(),
                "setup_code_required": setup_code_required(state, req),
                "oidc_enabled": state.auth.oidc_enabled(),
                "tls": tls_enabled,
                "public_url": state.public_url,
                "user": principal.map(auth::AuthPrincipal::to_json),
                // Without sign-in there is no user: the one at this desk runs the install, as the desk routes already treat them.
                "local_admin": !auth_enforced,
                "roles": auth::Role::ALL,
            }),
        ),
        ("POST", "/api/auth/setup") => {
            if state.auth.has_users() {
                return Some(respond_err(
                    stream,
                    403,
                    "initial admin setup already completed",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            if setup_code_required(state, req) {
                let expected = auth::AuthStore::setup_code(&root_cfg.data_dir).unwrap_or_default();
                let given = parsed["setup_code"].as_str().unwrap_or("").trim();
                if expected.is_empty()
                    || !crate::tripwire::ct_eq(given.as_bytes(), expected.as_bytes())
                {
                    crate::logging::warn(
                        "ergon::auth",
                        &format!(
                            "ergon: refused first-run Admin setup from {} (missing or wrong setup code)",
                            client_ip.map(|i| i.to_string()).unwrap_or_else(|| "unknown".to_string())
                        ),
                    );
                    return Some(respond_err(
                        stream,
                        403,
                        "first-run setup code required: it is printed in the server log (Coolify: your Ergon resource, Logs) and saved as setup-code.txt in the data folder",
                    ));
                }
            }
            let username = parsed["username"].as_str().unwrap_or("").trim();
            let password = parsed["password"].as_str().unwrap_or("");
            let display_name = parsed["display_name"]
                .as_str()
                .or_else(|| parsed["name"].as_str());
            let email = parsed["email"].as_str();
            let user = match state.auth.setup_initial_admin(
                username,
                password,
                display_name,
                email,
                &state.people,
                root_cfg,
            ) {
                Ok(u) => u,
                Err(msg) => {
                    let st = if msg.contains("already completed") { 403 } else { 400 };
                    return Some(respond_err(stream, st, &msg));
                }
            };
            auth::AuthStore::clear_setup_code(&root_cfg.data_dir);
            let linked_person = person_by_id(state, &user.person_id);
            let _ = runtime_for(state, &linked_person);
            let (raw_token, expires_at_ms) = match state.auth.create_session(&user, "password") {
                Ok(s) => s,
                Err(e) => return Some(respond_err(stream, 500, &e)),
            };
            let cookie = auth::session_cookie_header(&raw_token, tls_enabled, max_age_secs);
            let body = json!({
                "ok": true,
                "user": user.to_public_json(),
                "token": raw_token,
                "expires_at_ms": expires_at_ms,
            })
            .to_string();
            respond_h(
                stream,
                201,
                "application/json",
                &body,
                &[("Set-Cookie", cookie)],
            )
        }
        ("POST", "/api/auth/login") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let username = parsed["username"]
                .as_str()
                .or_else(|| parsed["email"].as_str())
                .or_else(|| parsed["identifier"].as_str())
                .unwrap_or("");
            let password = parsed["password"].as_str().unwrap_or("");
            let client_key = client_ip
                .map(|ip| ip.to_string())
                .unwrap_or_else(|| "local".to_string());
            match state.auth.login_local_with_code(username, password, parsed["code"].as_str().unwrap_or(""), &client_key) {
                Ok((user, raw_token, expires_at_ms)) => {
                    let linked_person = person_by_id(state, &user.person_id);
                    let _ = runtime_for(state, &linked_person);
                    let cookie = auth::session_cookie_header(&raw_token, tls_enabled, max_age_secs);
                    let body = json!({
                        "ok": true,
                        "user": user.to_public_json(),
                        "token": raw_token,
                        "expires_at_ms": expires_at_ms,
                    })
                    .to_string();
                    respond_h(
                        stream,
                        200,
                        "application/json",
                        &body,
                        &[("Set-Cookie", cookie)],
                    )
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        // A one-tap link: say whose it is, then (only on the tap) sign them in.
        ("POST", "/api/auth/invite") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let client_key = client_ip.map(|ip| ip.to_string()).unwrap_or_else(|| "local".to_string());
            match state.auth.redeem_invite(parsed["token"].as_str().unwrap_or(""), parsed["peek"] != true, &client_key) {
                Ok((user, None)) => respond_json(stream, 200, &json!({"name": user.display_name})),
                Ok((user, Some((raw_token, expires_at_ms)))) => {
                    let linked_person = person_by_id(state, &user.person_id);
                    let _ = runtime_for(state, &linked_person);
                    let cookie = auth::session_cookie_header(&raw_token, tls_enabled, expires_at_ms.saturating_sub(crate::records::now_millis()) / 1000);
                    let body = json!({"ok": true, "name": user.display_name, "expires_at_ms": expires_at_ms}).to_string();
                    respond_h(stream, 200, "application/json", &body, &[("Set-Cookie", cookie)])
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        // One scan: a link that signs this person's own phone in. It works once, for ten minutes. A company-account (SSO)
        // person gets no token, so the phone just opens Ergon and they sign in with their company account there.
        ("POST", "/api/auth/phone-link") => {
            let Some(p) = principal.filter(|p| !p.is_break_glass && p.api_key_scopes.is_none()) else {
                return Some(respond_err(stream, 401, "sign in with your own account first"));
            };
            let sso = state.auth.find_by_id(&p.user_id).is_some_and(|u| u.oidc_sub.is_some());
            match if sso { Ok((String::new(), 0)) } else { state.auth.mint_invite(&p.user_id, 10 * 60_000) } {
                Ok((token, expires_at_ms)) => respond_json(stream, 200, &json!({"token": (!sso).then_some(token), "expires_at_ms": expires_at_ms, "public_url": state.public_url})),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("POST", "/api/auth/logout") => {
            if let Some(tok) = auth::extract_bearer_token(req.authorization.as_deref())
                .or(req.session.as_deref())
            {
                state.auth.revoke_session(tok);
            }
            let cookie = auth::clear_session_cookie_header(tls_enabled);
            respond_h(
                stream,
                200,
                "application/json",
                r#"{"ok":true}"#,
                &[
                    ("Set-Cookie", cookie),
                    (
                        "Clear-Site-Data",
                        "\"cookies\", \"storage\", \"cache\"".to_string(),
                    ),
                ],
            )
        }
        ("GET", "/api/auth/two-step") => {
            let Some(p) = principal else { return Some(respond_err(stream, 401, "authentication required")) };
            respond_json(stream, 200, &json!({"enabled": crate::two_step::enabled(&state.cfg.data_dir, &p.user_id)}))
        }
        ("POST", "/api/auth/two-step/begin" | "/api/auth/two-step/confirm" | "/api/auth/two-step/disable") => {
            let Some(p) = principal.filter(|p| !p.is_break_glass) else { return Some(respond_err(stream, 401, "sign in with your own account first")) };
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let (root, code) = (&state.cfg.data_dir, parsed["code"].as_str().unwrap_or(""));
            let out = match req.path.as_str() {
                "/api/auth/two-step/begin" => crate::two_step::begin(root, &p.user_id, &p.username),
                "/api/auth/two-step/confirm" => crate::two_step::confirm(root, &p.user_id, code).map(|_| json!({"enabled": true})),
                _ => crate::two_step::disable(root, &p.user_id, Some(code)).map(|_| json!({"enabled": false})),
            };
            match out {
                Ok(v) => respond_json(stream, 200, &v),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/auth/two-step/reset") => {
            // A lost phone: an administrator switches it off for that person, who signs in with the password and sets it up again.
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            match crate::two_step::disable(&state.cfg.data_dir, parsed["user_id"].as_str().unwrap_or(""), None) {
                Ok(()) => respond_json(stream, 200, &json!({"ok": true})),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/auth/password") => {
            let Some(p) = principal else {
                return Some(respond_err(stream, 401, "authentication required"));
            };
            if p.is_break_glass {
                return Some(respond_err(
                    stream,
                    400,
                    "break-glass sessions cannot change a user password via /api/auth/password; use PATCH /api/auth/users/:id",
                ));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let cur = parsed["current_password"].as_str().unwrap_or("");
            let next = parsed["new_password"].as_str().unwrap_or("");
            match state.auth.change_own_password(
                &p.user_id,
                cur,
                next,
                p.session_token_hash.as_deref(),
            ) {
                Ok(()) => respond_json(stream, 200, &json!({"ok": true})),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/auth/users") => respond_json(
            stream,
            200,
            &json!({
                "users": state.auth.list_users_public(),
                "roles": auth::Role::ALL,
            }),
        ),
        ("POST", "/api/auth/users") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let username = parsed["username"].as_str().unwrap_or("");
            let password = parsed["password"].as_str().unwrap_or("");
            let role = parsed["role"].as_str().unwrap_or("member");
            let display_name = parsed["display_name"]
                .as_str()
                .or_else(|| parsed["name"].as_str());
            let email = parsed["email"].as_str();
            match state.auth.create_user(
                username,
                password,
                role,
                display_name,
                email,
                &state.people,
                root_cfg,
            ) {
                Ok(user) => {
                    let linked_person = person_by_id(state, &user.person_id);
                    let _ = runtime_for(state, &linked_person);
                    respond_json(stream, 201, &json!({"user": user.to_public_json()}))
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("PATCH", path) if path.starts_with("/api/auth/users/") => {
            let raw_id = path.strip_prefix("/api/auth/users/").unwrap_or("").trim();
            let id = percent_decode(raw_id).trim().to_string();
            if id.is_empty() || id.contains('/') || id.contains("..") {
                return Some(respond_err(stream, 404, "user not found"));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match state.auth.update_user(&id, &parsed, &state.people, root_cfg) {
                Ok(user) => respond_json(stream, 200, &json!({"user": user.to_public_json()})),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("DELETE", path) if path.starts_with("/api/auth/users/") => {
            let raw_id = path.strip_prefix("/api/auth/users/").unwrap_or("").trim();
            let id = percent_decode(raw_id).trim().to_string();
            if id.is_empty() || id.contains('/') || id.contains("..") {
                return Some(respond_err(stream, 404, "user not found"));
            }
            match state.auth.delete_user(&id) {
                Ok(user) => respond_json(
                    stream,
                    200,
                    &json!({"ok": true, "deleted": user.to_public_json()}),
                ),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/auth/oidc/config") => {
            respond_json(stream, 200, &state.auth.oidc_config_public())
        }
        ("PUT", "/api/auth/oidc/config") | ("POST", "/api/auth/oidc/config") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match state.auth.update_oidc_config(&parsed) {
                Ok(cfg_json) => respond_json(stream, 200, &cfg_json),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/auth/oidc/login") => {
            let next = query_param(&req.query, "next").unwrap_or_else(|| "/".to_string());
            match state.auth.start_oidc_login(&next, &req_origin) {
                Ok((auth_url, oidc_state)) => {
                    let bind = format!(
                        "{}={}; Path=/api/auth/oidc; HttpOnly; SameSite=Lax; Max-Age=600{}",
                        auth::OIDC_STATE_COOKIE,
                        crate::tripwire::sha256_hex(oidc_state.as_bytes()),
                        if tls_enabled { "; Secure" } else { "" }
                    );
                    if query_param(&req.query, "json").as_deref() == Some("1") {
                        let body = json!({"authorization_url": auth_url}).to_string();
                        respond_h(stream, 200, "application/json", &body, &[("Set-Cookie", bind)])
                    } else {
                        respond_h(
                            stream,
                            302,
                            "text/plain; charset=utf-8",
                            "",
                            &[("Location", auth_url), ("Set-Cookie", bind)],
                        )
                    }
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/auth/oidc/callback") => {
            // A person in a browser gets the sign-in page back with one plain sentence; the API gets the JSON error.
            let as_json = query_param(&req.query, "json").as_deref() == Some("1");
            let fail = |stream: &mut ConnStream, status: u16, msg: &str| {
                if as_json {
                    return respond_err(stream, status, msg);
                }
                let plain = if status == 403 { msg } else { "Sign-in with your company account did not finish. Try again, or ask your administrator." };
                let to = format!("/#sso_error={}", auth::url_encode_component(plain));
                respond_h(stream, 302, "text/plain; charset=utf-8", "", &[("Location", to)])
            };
            if let Some(err) = query_param(&req.query, "error").filter(|s| !s.is_empty()) {
                let desc = query_param(&req.query, "error_description").unwrap_or_default();
                let msg = if desc.is_empty() {
                    format!("OIDC provider rejected sign-in: {err}")
                } else {
                    format!("OIDC provider rejected sign-in: {err} ({desc})")
                };
                return Some(fail(stream, 400, &msg));
            }
            let code = query_param(&req.query, "code").unwrap_or_default();
            let state_param = query_param(&req.query, "state").unwrap_or_default();
            let bound = req
                .cookie_raw
                .as_deref()
                .unwrap_or("")
                .split(';')
                .filter_map(|c| c.trim().split_once('='))
                .find(|(k, _)| *k == auth::OIDC_STATE_COOKIE)
                .is_some_and(|(_, v)| {
                    crate::tripwire::ct_eq(
                        v.trim().as_bytes(),
                        crate::tripwire::sha256_hex(state_param.trim().as_bytes()).as_bytes(),
                    )
                });
            if !bound {
                return Some(fail(
                    stream,
                    400,
                    "invalid or expired OIDC state parameter (start sign-in again from this browser)",
                ));
            }
            match state
                .auth
                .complete_oidc_callback(&code, &state_param, &state.people, root_cfg)
            {
                Ok((user, raw_token, expires_at_ms, redirect_after)) => {
                    let linked_person = person_by_id(state, &user.person_id);
                    let _ = runtime_for(state, &linked_person);
                    let cookie = auth::session_cookie_header(&raw_token, tls_enabled, max_age_secs);
                    if as_json {
                        let body = json!({
                            "ok": true,
                            "user": user.to_public_json(),
                            "token": raw_token,
                            "expires_at_ms": expires_at_ms,
                            "redirect": redirect_after,
                        })
                        .to_string();
                        respond_h(
                            stream,
                            200,
                            "application/json",
                            &body,
                            &[("Set-Cookie", cookie)],
                        )
                    } else {
                        respond_h(
                            stream,
                            302,
                            "text/plain; charset=utf-8",
                            "",
                            &[("Location", redirect_after), ("Set-Cookie", cookie)],
                        )
                    }
                }
                Err((status, msg)) => fail(stream, status, &msg),
            }
        }
        ("GET", "/api/version") => {
            respond_bytes(stream, 200, "application/json", VERSION_JSON_BYTES, &[])
        }
        ("GET", "/api/update") => {
            let is_admin = update_admin_ok(state, req, principal, auth_enforced);
            respond_json(
                stream,
                200,
                &state
                    .updater
                    .snapshot_for_caller(is_admin, state.gate_token.is_some()),
            )
        }
        ("POST", "/api/update/check") => {
            let is_admin = update_admin_ok(state, req, principal, auth_enforced);
            if !is_admin {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "admin privileges are required to check for updates on a shared host"}),
                ));
            }
            let _ = state.updater.check_now();
            respond_json(
                stream,
                200,
                &state
                    .updater
                    .snapshot_for_caller(true, state.gate_token.is_some()),
            )
        }
        ("POST", "/api/update/mode") => {
            let is_admin = update_admin_ok(state, req, principal, auth_enforced);
            if !is_admin {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "admin privileges are required to change update mode"}),
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(raw_mode) = parsed["mode"].as_str() else {
                return Some(respond_err(stream, 400, "mode is required (off, notify, or auto)"));
            };
            let Some(mode) = update::Mode::parse_strict(raw_mode) else {
                return Some(respond_err(stream, 400, "mode must be off, notify, or auto"));
            };
            match state.updater.set_mode(mode) {
                Ok(_) => respond_json(
                    stream,
                    200,
                    &state
                        .updater
                        .snapshot_for_caller(true, state.gate_token.is_some()),
                ),
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("POST", "/api/update/apply")
        | ("POST", "/api/update/install")
        | ("POST", "/api/update/restart") => {
            // Local loopback admins (when ungated) and authenticated admins behind a
            // hosting gate may install updates and restart; non-admins and unauthenticated
            // LAN callers are strictly refused with 403.
            let is_admin = update_admin_ok(state, req, principal, auth_enforced);
            if !is_admin {
                let msg = if state.gate_token.is_some() {
                    "admin privileges are required to install updates or restart a gated Ergon host"
                } else {
                    "updating is only allowed from this machine, not through a shared address"
                };
                return Some(respond_json(stream, 403, &json!({"error": msg})));
            }
            if req.path == "/api/update/apply" || req.path == "/api/update/install" {
                let anyway = serde_json::from_slice::<Value>(&req.body).is_ok_and(|b| b["anyway"] == json!(true));
                match if anyway { state.updater.apply_authorized_anyway() } else { state.updater.apply_authorized() } {
                    Ok(v) => {
                        let mut snap = state
                            .updater
                            .snapshot_for_caller(true, state.gate_token.is_some());
                        snap["applied"] = json!(v);
                        snap["installed"] = json!(v);
                        respond_json(stream, 200, &snap)
                    }
                    Err(e) => respond_err(stream, 409, &e),
                }
            } else if state.updater.snapshot()["staged"].as_str().is_none() {
                respond_err(stream, 409, "no update is waiting for a restart")
            } else if RUNS_IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                respond_err(stream, 409, "a task is still running; restart when it has finished")
            } else {
                let _ = respond_json(stream, 200, &json!({"restarting": true}));
                let up = state.updater.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    if let Err(e) = up.restart_authorized() {
                        crate::logging::error("ergon::server", &format!("ergon: restart failed: {e}"));
                    }
                });
                Ok(())
            }
        }
        ("GET", "/api/status") => {
            let mut recovered: Vec<String> = Vec::new();
            if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                let st = runtime.store.lock().unwrap();
                if let Some(s) = &st.recovered {
                    recovered.push(s.clone());
                }
            } else {
                {
                    let people = state.people.read().unwrap();
                    if !people.recovered.is_empty() {
                        recovered.extend(people.recovered.iter().cloned());
                    }
                }
                {
                    let lib = state.library.lock().unwrap();
                    if let Some(s) = &lib.recovered {
                        recovered.push(s.clone());
                    }
                }
                {
                    let runtimes = state.runtimes.read().unwrap();
                    for rt in runtimes.values() {
                        let st = rt.store.lock().unwrap();
                        if let Some(s) = &st.recovered {
                            recovered.push(s.clone());
                        }
                    }
                }
            }
            if let Some(s) = &state.live_runs_recovered {
                recovered.push(s.clone());
            }
            if recovered.len() > 1 {
                recovered.sort();
                recovered.dedup();
            }
            let eff = effective_cfg(state, runtime);
            let live = state.model_cfg.lock().unwrap();
            let model_configured = eff.model_configured();
            let model_id = eff.model_id;
            let model_base_url = eff.model_base_url;
            let has_personal = load_person_model_override(&runtime.cfg.data_dir).is_some();
            let auto_detected = !has_personal && live.auto_detected;
            drop(live);
            let is_loopback = is_loopback_url(&model_base_url);
            let oidc_enabled = state.auth.oidc_enabled();
            respond_json_with(stream, 200, |buf| {
                buf.extend_from_slice(br#"{"version":"#);
                search::write_json_str(buf, env!("CARGO_PKG_VERSION"));
                buf.extend_from_slice(br#","model_configured":"#);
                search::write_json_bool(buf, model_configured);
                buf.extend_from_slice(br#","model":"#);
                search::write_json_str(buf, &model_id);
                buf.extend_from_slice(br#","model_base_url":"#);
                search::write_json_str(buf, &model_base_url);
                buf.extend_from_slice(br#","is_loopback_model":"#);
                search::write_json_bool(buf, is_loopback);
                buf.extend_from_slice(br#","auto_detected":"#);
                search::write_json_bool(buf, auto_detected);
                buf.extend_from_slice(br#","auth_required":"#);
                search::write_json_bool(buf, auth_enforced);
                buf.extend_from_slice(br#","tls":"#);
                search::write_json_bool(buf, tls_enabled);
                buf.extend_from_slice(
                    br#","capabilities":{"sse":true,"skills":true,"routines":true,"playbooks":true,"pipelines":true,"search":true,"receipts_export":true,"cancel":true,"scheduler":"#,
                );
                search::write_json_bool(buf, state.scheduler_enabled);
                buf.extend_from_slice(
                    br#","file_history":true,"audit_bundle":true,"backups":true,"tripwire":true,"file_edit":true,"table_query":true,"pdf_export":true,"connectors":true,"mcp":true,"clients":true,"metering":true,"vault_search":true,"client_crm":true,"time_entries":true,"invoicing":true,"run_resume":true,"diagnostics":true,"help":true,"auth":true,"oidc":"#,
                );
                search::write_json_bool(buf, oidc_enabled);
                buf.extend_from_slice(br#","tls":"#);
                search::write_json_bool(buf, tls_enabled);
                buf.extend_from_slice(br#","management_compiled":"#);
                search::write_json_bool(buf, cfg!(feature = "management"));
                buf.extend_from_slice(br#"},"scheduler_enabled":"#);
                search::write_json_bool(buf, state.scheduler_enabled);
                buf.extend_from_slice(br#","person":{"id":"#);
                search::write_json_str(buf, &person.id);
                buf.extend_from_slice(br#","name":"#);
                search::write_json_str(buf, &person.name);
                buf.extend_from_slice(br#","role":"#);
                search::write_json_str(buf, &person.role);
                buf.extend_from_slice(br#"},"store_recovered":["#);
                for (i, item) in recovered.iter().enumerate() {
                    if i > 0 {
                        buf.push(b',');
                    }
                    search::write_json_str(buf, item);
                }
                let scheme = if tls_enabled { "https" } else { "http" };
                buf.extend_from_slice(br#"],"network_urls":["#);
                // The company's own address first (a phone anywhere can use it), then this computer's addresses on its network.
                let urls = state.public_url.iter().cloned().chain(state.local_ips.iter().map(|ip| format!("{scheme}://{ip}:{}", state.listen_port)));
                for (i, u) in urls.enumerate() {
                    if i > 0 {
                        buf.push(b',');
                    }
                    search::write_json_str(buf, &u);
                }
                buf.extend_from_slice(b"]}");
            })
        }
        ("GET", "/api/config") => {
            if !auth_enforced
                && (state.gate_token.is_some()
                    || !host_allowed(req.host.as_deref().unwrap_or(""), &[]))
            {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "model settings are only available from this machine, not through a shared address"}),
                ));
            }
            let eff = effective_cfg(state, runtime);
            let live_meta = state.model_cfg.lock().unwrap().clone();
            let gateways: Vec<Value> = detect_local_gateways()
                .into_iter()
                .map(|g| g.to_json())
                .collect();
            let model_pricing = records::effective_model_pricing_json(&root_cfg.data_dir);
            respond_json(
                stream,
                200,
                &json!({
                    "model_base_url": eff.model_base_url,
                    "model_id": eff.model_id,
                    "has_api_key": eff.api_key.is_some(),
                    "model_configured": eff.model_configured(),
                    "is_loopback": is_loopback_url(&eff.model_base_url),
                    "auto_detected": live_meta.auto_detected,
                    "detected_gateways": gateways,
                    "model_pricing": model_pricing,
                }),
            )
        }
        ("PUT", "/api/config") | ("POST", "/api/config") => {
            if !auth_enforced
                && (state.gate_token.is_some()
                    || !host_allowed(req.host.as_deref().unwrap_or(""), &[]))
            {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "changing model settings is only allowed from this machine, not through a shared address"}),
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let has_pricing = parsed.get("model_pricing").is_some_and(|v| !v.is_null());
            let has_model_fields = parsed.get("model_base_url").is_some_and(|v| !v.is_null())
                || parsed.get("model_id").is_some_and(|v| !v.is_null())
                || parsed.get("api_key").is_some_and(|v| !v.is_null())
                || parsed["clear_api_key"].as_bool().unwrap_or(false);

            if !has_pricing || has_model_fields {
                let base = parsed["model_base_url"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .trim_end_matches('/')
                    .to_string();
                let model_id = parsed["model_id"].as_str().unwrap_or("").trim().to_string();
                if !(base.starts_with("http://") || base.starts_with("https://"))
                    || parse_url_host_port(&base).is_none()
                {
                    return Some(respond_err(
                        stream,
                        400,
                        "model_base_url must be a valid http:// or https:// URL",
                    ));
                }
                if model_id.is_empty() {
                    return Some(respond_err(stream, 400, "model_id is required"));
                }
                let clear_key = parsed["clear_api_key"].as_bool().unwrap_or(false);
                let next_key = if clear_key {
                    None
                } else if let Some(raw_k) = parsed["api_key"].as_str() {
                    let k = raw_k.trim().to_string();
                    if k.is_empty() {
                        state.model_cfg.lock().unwrap().api_key.clone()
                    } else {
                        Some(k)
                    }
                } else {
                    state.model_cfg.lock().unwrap().api_key.clone()
                };
                let saved = SavedModelConfig {
                    model_base_url: base.clone(),
                    model_id: model_id.clone(),
                    api_key: next_key.clone(),
                };
                if let Err(e) = save_model_config(&root_cfg.data_dir, &saved) {
                    return Some(respond_err(stream, 500, &e));
                }
                {
                    let mut live = state.model_cfg.lock().unwrap();
                    live.model_base_url = base;
                    live.model_id = model_id;
                    live.api_key = next_key;
                    live.auto_detected = false;
                }
            }
            if has_pricing {
                if let Err(e) = records::save_model_pricing_overrides(
                    &root_cfg.data_dir,
                    &parsed["model_pricing"],
                ) {
                    return Some(respond_err(stream, 400, &e));
                }
            }
            let eff = effective_cfg(state, runtime);
            let live_meta = state.model_cfg.lock().unwrap().clone();
            let model_pricing = records::effective_model_pricing_json(&root_cfg.data_dir);
            respond_json(
                stream,
                200,
                &json!({
                    "model_base_url": eff.model_base_url,
                    "model_id": eff.model_id,
                    "has_api_key": eff.api_key.is_some(),
                    "model_configured": eff.model_configured(),
                    "is_loopback": is_loopback_url(&eff.model_base_url),
                    "auto_detected": live_meta.auto_detected,
                    "model_pricing": model_pricing,
                }),
            )
        }
        ("GET", "/api/config/personal") => {
            respond_json(stream, 200, &personal_config_json(state, runtime))
        }
        // Employees cannot set, change or clear their own key: the management app assigns them.
        ("PUT" | "POST" | "DELETE", "/api/config/personal") => respond_err(
            stream,
            403,
            "model keys are assigned by your administrator in the management app",
        ),
        ("GET", "/api/people") => {
            if auth_enforced && !principal.is_some_and(|p| p.role.is_admin()) {
                return Some(respond_json(
                    stream,
                    200,
                    &json!({
                        "people": [person.to_json()],
                        "active": person.id,
                    }),
                ));
            }
            let people = state.people.read().unwrap();
            let mut v = people.to_json();
            v["active"] = json!(person.id);
            respond_json(stream, 200, &v)
        }
        ("POST", "/api/people") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let name = parsed["name"].as_str().unwrap_or("").trim().to_string();
            if name.is_empty() {
                return Some(respond_err(stream, 400, "name is required"));
            }
            let role = parsed["role"].as_str().unwrap_or("").trim().to_string();
            let person = {
                let mut people = state.people.write().unwrap();
                let p = people.add(&name, &role);
                people.save(root_cfg);
                p
            };
            // Create their dirs + seeded memory now, so the person is
            // real on disk from this moment.
            let _ = runtime_for(state, &person);
            respond_json(stream, 201, &person.to_json())
        }
        ("POST", "/api/active-person") | ("POST", "/api/people/switch") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["id"]
                .as_str()
                .or_else(|| parsed["person_id"].as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if auth_enforced {
                let Some(p) = principal else {
                    return Some(respond_err(stream, 401, "authentication required"));
                };
                if !p.role.is_admin() && id != p.home_person_id {
                    return Some(respond_err(
                        stream,
                        403,
                        "forbidden: non-admin users cannot switch into another person's workspace",
                    ));
                }
                {
                    let people = state.people.read().unwrap();
                    if !people.people.iter().any(|item| item.id == id) {
                        return Some(respond_err(stream, 404, "person not found"));
                    }
                }
                if p.role.is_admin() {
                    if let Some(ref tok_hash) = p.session_token_hash {
                        if let Err(e) = state.auth.switch_admin_session_person(tok_hash, &id) {
                            return Some(respond_err(stream, 500, &e));
                        }
                    }
                }
                if p.role.is_admin() {
                    let people = state.people.read().unwrap();
                    let mut v = people.to_json();
                    v["active"] = json!(id);
                    return Some(respond_json(stream, 200, &v));
                }
                return Some(respond_json(
                    stream,
                    200,
                    &json!({
                        "people": [person.to_json()],
                        "active": person.id,
                    }),
                ));
            }
            {
                let people = state.people.read().unwrap();
                if !people.people.iter().any(|p| p.id == id) {
                    return Some(respond_err(stream, 404, "person not found"));
                }
            }
            // Legacy single-user loopback mode (zero accounts, no TLS):
            // move only this browser session, or the global pointer for
            // cookie-less API clients.
            let mut set_cookie: Option<String> = None;
            if session_known(state, &req.session) {
                let sid = req.session.clone().unwrap();
                insert_session(state, sid, id.clone());
            } else {
                {
                    let mut people = state.people.write().unwrap();
                    people.active = id.clone();
                    people.save(root_cfg);
                }
                let sid = new_session_id();
                insert_session(state, sid.clone(), id.clone());
                set_cookie = Some(format!(
                    "ergon_session={sid}; Path=/; HttpOnly; SameSite=Lax"
                ));
            }
            let people = state.people.read().unwrap();
            let mut v = people.to_json();
            v["active"] = json!(id);
            match set_cookie {
                Some(cookie) => respond_h(
                    stream,
                    200,
                    "application/json",
                    &v.to_string(),
                    &[("Set-Cookie", cookie)],
                ),
                None => respond_json(stream, 200, &v),
            }
        }
        ("GET", "/api/memory") => {
            let content = runtime.cfg.read_memory();
            let health = skills::audit_memory_health(&runtime.cfg);
            respond_json(
                stream,
                200,
                &json!({"person_id": person.id, "content": content, "health": health}),
            )
        }
        ("GET", "/api/learning") => respond_json(stream, 200, &crate::desk_learning::stats(&runtime.cfg.data_dir)),
        ("GET", "/api/memory/health") => {
            let mut health = skills::audit_memory_health(&runtime.cfg);
            if let Some(obj) = health.as_object_mut() {
                obj.insert("person_id".to_string(), json!(person.id));
            }
            respond_json(stream, 200, &health)
        }
        ("POST", "/api/memory/heal") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let mode = parsed["mode"].as_str().unwrap_or("all");
            match skills::heal_memory(&runtime.cfg, mode) {
                Ok(mut out) => {
                    state.search_cache.invalidate(&person.id);
                    if let Some(obj) = out.as_object_mut() {
                        obj.insert("person_id".to_string(), json!(person.id));
                    }
                    respond_json(stream, 200, &out)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/library") => {
            let lib = state.library.lock().unwrap();
            respond_json(
                stream,
                200,
                &json!({
                    "items": lib.items.iter().map(|i| i.to_json()).collect::<Vec<_>>(),
                }),
            )
        }
        ("GET", "/api/plugins") => {
            respond_json(stream, 200, &crate::plugins::list_plugins_json(&runtime.cfg.data_dir))
        }
        ("GET", "/api/token-economy") => {
            respond_json(stream, 200, &crate::token_economy::summary_json(&runtime.cfg.data_dir))
        }
        ("GET", "/api/economy/stats") => {
            respond_json(stream, 200, &crate::token_economy::economy_stats_json(&runtime.cfg.data_dir))
        }
        ("GET", "/api/plugins/recommendations") => {
            respond_json(stream, 200, &crate::plugins::recommendations_json(&runtime.cfg.data_dir, false))
        }
        ("POST", "/api/plugins/recommendations/scan") => {
            crate::plugin_detect::invalidate_host_app_cache();
            respond_json(stream, 200, &crate::plugins::recommendations_json(&runtime.cfg.data_dir, true))
        }
        ("POST", "/api/plugins/recommendations/dismiss") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let res = if parsed["reset"].as_bool() == Some(true) {
                crate::plugins::reset_dismissed_recommendations(&runtime.cfg.data_dir)
            } else {
                let id = parsed["plugin_id"].as_str().unwrap_or("");
                crate::plugins::dismiss_recommendation(&runtime.cfg.data_dir, id)
            };
            match res {
                Ok(v) => respond_json(stream, 200, &v),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/plugins/toggle") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["plugin_id"].as_str().unwrap_or("");
            let enabled = parsed["enabled"].as_bool();
            let preferred_mode = parsed["preferred_mode"].as_str();
            match crate::plugins::toggle_plugin(&runtime.cfg.data_dir, id, enabled, preferred_mode) {
                Ok(plugin) => respond_json(stream, 200, &json!({ "plugin": plugin })),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/plugins/action") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let plugin_id = parsed["plugin_id"].as_str().unwrap_or("");
            let action = parsed["action"].as_str().unwrap_or("");
            let mode = parsed["mode"].as_str().filter(|s| !s.is_empty() && *s != "auto");
            let thread_id = parsed["thread_id"].as_str().unwrap_or("");
            let args = if parsed["args"].is_null() {
                json!({})
            } else {
                parsed["args"].clone()
            };
            let plugin_name = crate::plugins::find_plugin_for_person(&runtime.cfg.data_dir, plugin_id)
                .map(|p| p.name)
                .unwrap_or_else(|| plugin_id.to_string());
            let run_id = format!("plugin-{}", records::now_millis());
            state.events.publish(
                "tool_start",
                &person.id,
                &run_id,
                thread_id,
                json!({
                    "tool": "run_plugin_action",
                    "plugin_id": plugin_id,
                    "plugin_name": plugin_name,
                    "action": action,
                    "mode": mode.unwrap_or("local"),
                    "label": format!("{plugin_name} · {action}"),
                    "ts_ms": records::now_millis(),
                }),
            );
            match crate::plugins::execute_plugin_action(
                &runtime.cfg,
                plugin_id,
                action,
                mode,
                &args,
                thread_id,
            ) {
                Ok((output, resolved_mode)) => {
                    state.events.publish(
                        "tool_done",
                        &person.id,
                        &run_id,
                        thread_id,
                        json!({
                            "tool": "run_plugin_action",
                            "plugin_id": plugin_id,
                            "plugin_name": plugin_name,
                            "action": action,
                            "mode": resolved_mode,
                            "ok": true,
                            "label": format!("{plugin_name} · {action}"),
                            "summary": crate::truncate(&output, 240),
                            "ts_ms": records::now_millis(),
                        }),
                    );
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "mode": resolved_mode,
                            "output": output,
                        }),
                    )
                }
                Err(e) => {
                    state.events.publish(
                        "error",
                        &person.id,
                        &run_id,
                        thread_id,
                        json!({
                            "tool": "run_plugin_action",
                            "plugin_id": plugin_id,
                            "plugin_name": plugin_name,
                            "action": action,
                            "label": format!("{plugin_name} · {action}"),
                            "summary": crate::truncate(&e, 240),
                            "ts_ms": records::now_millis(),
                        }),
                    );
                    respond_err(stream, 400, &e)
                }
            }
        }
        ("GET", "/api/plugins/oauth/apps") => {
            respond_json(
                stream,
                200,
                &crate::plugin_cloud::list_oauth_suites_json(
                    &root_cfg.data_dir,
                    &runtime.cfg.data_dir,
                    &req_origin,
                ),
            )
        }
        ("GET", "/api/connections") => respond_json(
            stream,
            200,
            &crate::connections::connections_json(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                &req_origin,
                admin_local_or_auth(state, req, principal, auth_enforced),
            ),
        ),
        ("PUT" | "POST", "/api/connections/access") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required to change connections"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            match crate::connections::set_access(
                &root_cfg.data_dir,
                parsed["id"].as_str().unwrap_or(""),
                parsed["access"].as_str().unwrap_or(""),
            ) {
                Ok(()) => respond_json(stream, 200, &json!({"ok": true})),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("PUT" | "POST", "/api/plugins/oauth/apps") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required to register the company's sign-in app"));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match crate::plugin_cloud::save_oauth_app_config(&root_cfg.data_dir, &parsed) {
                Ok(()) => {
                    respond_json(
                        stream,
                        200,
                        &crate::plugin_cloud::list_oauth_suites_json(
                            &root_cfg.data_dir,
                            &runtime.cfg.data_dir,
                            &req_origin,
                        ),
                    )
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET" | "POST", "/api/plugins/oauth/start") => {
            let parsed = if req.method == "POST" {
                serde_json::from_slice::<Value>(&req.body).unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let provider = parsed["provider"]
                .as_str()
                .map(str::to_string)
                .or_else(|| query_param(&req.query, "provider"))
                .unwrap_or_default();
            let return_to = parsed["return_to"]
                .as_str()
                .map(str::to_string)
                .or_else(|| query_param(&req.query, "return_to"))
                .unwrap_or_else(|| "/".to_string());
            match crate::plugin_cloud::start_oauth_flow(
                &root_cfg.data_dir,
                &person.id,
                &runtime.cfg.data_dir,
                &provider,
                &req_origin,
                &return_to,
            ) {
                Ok(auth_url) => {
                    if req.method == "POST"
                        || query_param(&req.query, "json").as_deref() == Some("1")
                    {
                        respond_json(
                            stream,
                            200,
                            &json!({ "ok": true, "authorization_url": auth_url }),
                        )
                    } else {
                        respond_h(
                            stream,
                            302,
                            "text/plain; charset=utf-8",
                            "",
                            &[("Location", auth_url)],
                        )
                    }
                }
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/plugins/oauth/callback") => {
            if let Some(err) = query_param(&req.query, "error").filter(|s| !s.is_empty()) {
                let desc = query_param(&req.query, "error_description").unwrap_or_default();
                let msg = if desc.is_empty() {
                    format!("OAuth sign-in rejected: {err}")
                } else {
                    format!("OAuth sign-in rejected: {err} ({desc})")
                };
                if query_param(&req.query, "json").as_deref() == Some("1") {
                    return Some(respond_err(stream, 400, &msg));
                }
                let loc = format!(
                    "/?plugin_oauth_error={}",
                    crate::auth::url_encode_component(&msg)
                );
                return Some(respond_h(
                    stream,
                    302,
                    "text/plain; charset=utf-8",
                    "",
                    &[("Location", loc)],
                ));
            }
            let code = query_param(&req.query, "code").unwrap_or_default();
            let state_param = query_param(&req.query, "state").unwrap_or_default();
            // Without sign-in enforced there is no session; the request's person stands in.
            let session_pid = match principal {
                Some(p) => Some(p.active_person_id.as_str()),
                None if !auth_enforced => Some(person.id.as_str()),
                None => None,
            };
            match crate::plugin_cloud::complete_oauth_callback(
                &root_cfg.data_dir,
                &code,
                &state_param,
                session_pid,
            ) {
                Ok((provider, account_email, return_to)) => {
                    crate::ui_cards::mark_signed_in(&runtime.cfg.data_dir, &provider);
                    if query_param(&req.query, "json").as_deref() == Some("1") {
                        respond_json(
                            stream,
                            200,
                            &json!({
                                "ok": true,
                                "provider": provider,
                                "account_email": account_email,
                                "return_to": return_to,
                            }),
                        )
                    } else {
                        let sep = if return_to.contains('?') { '&' } else { '?' };
                        let loc = format!(
                            "{return_to}{sep}plugin_connected={}",
                            crate::auth::url_encode_component(&provider)
                        );
                        respond_h(
                            stream,
                            302,
                            "text/plain; charset=utf-8",
                            "",
                            &[("Location", loc)],
                        )
                    }
                }
                Err((status, msg)) => {
                    if query_param(&req.query, "json").as_deref() == Some("1") {
                        respond_err(stream, status, &msg)
                    } else {
                        let loc = format!(
                            "/?plugin_oauth_error={}",
                            crate::auth::url_encode_component(&msg)
                        );
                        respond_h(
                            stream,
                            302,
                            "text/plain; charset=utf-8",
                            "",
                            &[("Location", loc)],
                        )
                    }
                }
            }
        }
        ("POST", "/api/plugins/oauth/disconnect") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let provider = parsed["provider"].as_str().unwrap_or("");
            match crate::plugin_cloud::disconnect_provider(&runtime.cfg.data_dir, provider) {
                Ok(()) => {
                    respond_json(
                        stream,
                        200,
                        &crate::plugin_cloud::list_oauth_suites_json(
                            &root_cfg.data_dir,
                            &runtime.cfg.data_dir,
                            &req_origin,
                        ),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/plugins/registry") => {
            respond_json(
                stream,
                200,
                &crate::plugin_registry::registry_status_json(&root_cfg.data_dir),
            )
        }
        ("GET", "/api/plugins/registry/updates") => {
            respond_json(stream, 200, &crate::plugin_registry::pending_updates_json(&root_cfg.data_dir))
        }
        ("POST", "/api/plugins/registry/updates/approve" | "/api/plugins/registry/updates/rollback") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required to change the app catalog"));
            }
            let res = if req.path.ends_with("/approve") {
                crate::plugin_registry::approve_pending_updates(&root_cfg.data_dir)
            } else {
                crate::plugin_registry::roll_back_updates(&root_cfg.data_dir).map(|()| json!({"rolled_back": true}))
            };
            match res {
                Ok(v) => respond_json(stream, 200, &v),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("PUT" | "POST", "/api/plugins/registry/config") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_err(stream, 403, "forbidden: admin role required to change where catalog updates come from"));
            }
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            match crate::plugin_registry::update_registry_config(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                &parsed,
            ) {
                Ok(v) => respond_json(stream, 200, &v),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/plugins/registry/sync") => {
            match crate::plugin_registry::sync_registry_now(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
            ) {
                Ok(v) => respond_json(stream, 200, &v),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/plugins/registry/search") => {
            let q = query_param(&req.query, "q").unwrap_or_default();
            respond_json(
                stream,
                200,
                &crate::plugin_registry::search_registry(
                    &root_cfg.data_dir,
                    &runtime.cfg.data_dir,
                    &q,
                ),
            )
        }
        ("POST", "/api/plugins/registry/install") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let is_admin = !auth_enforced || principal.is_some_and(|p| p.role.is_admin());
            match crate::plugins::install_registry_plugin(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                &parsed,
                is_admin,
            ) {
                Ok(v) => respond_json(stream, 200, &v),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("POST", "/api/plugins/registry/uninstall") => {
            let parsed: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 400, "request body is not valid JSON")),
            };
            let id = parsed["plugin_id"].as_str().unwrap_or("");
            match crate::plugins::uninstall_registry_plugin(&runtime.cfg.data_dir, id) {
                Ok(v) => respond_json(stream, 200, &v),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        ("GET", "/api/suite") => {
            let lib = state.library.lock().unwrap();
            let suite = library::load_suite(&runtime.cfg.data_dir);
            let installed: Vec<Value> = suite
                .resolved(&lib)
                .iter()
                .map(|i| i.to_json())
                .collect();
            respond_json(
                stream,
                200,
                &json!({"person_id": person.id, "installed": installed}),
            )
        }
        ("POST", "/api/suite/install") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["item_id"].as_str().unwrap_or("");
            let lib = state.library.lock().unwrap();
            match lib.get(id) {
                None => respond_err(stream, 404, "library item not found"),
                Some(item) if item.builtin => respond_err(stream, 400, "that item is built into every agent already"),
                Some(item) => {
                    library::with_suite_lock(&runtime.cfg.data_dir, || {
                        let mut suite = library::load_suite(&runtime.cfg.data_dir);
                        suite.install(&item.id);
                        library::save_suite(&runtime.cfg.data_dir, &suite);
                    });
                    if crate::desk::SUITE_APP_IDS.contains(&item.id.as_str()) {
                        let _ = crate::desk::mark_installed(&root_cfg.data_dir, &item.id);
                    }
                    respond_json(stream, 200, &json!({"installed": item.id}))
                }
            }
        }
        ("POST", "/api/suite/remove") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let id = parsed["item_id"].as_str().unwrap_or("");
            library::with_suite_lock(&runtime.cfg.data_dir, || {
                let mut suite = library::load_suite(&runtime.cfg.data_dir);
                suite.remove(id);
                library::save_suite(&runtime.cfg.data_dir, &suite);
            });
            respond_json(stream, 200, &json!({"removed": id}))
        }
        ("POST", "/api/library/apps") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to register company apps",
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            let id = parsed["id"].as_str();
            let name = parsed["name"].as_str().unwrap_or("");
            let description = parsed["description"].as_str().unwrap_or("");
            let url = parsed["url"].as_str().unwrap_or("");
            let agent_tools_url = parsed["agent_tools_url"].as_str().unwrap_or("");
            let template = parsed["template"].as_str().unwrap_or("").to_string();
            let fields: Vec<String> = parsed["fields"]
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let auto_install = parsed["auto_install"].as_bool().unwrap_or(false);
            let mut lib = state.library.lock().unwrap();
            match lib.publish_hosted_app(
                id,
                name,
                description,
                url,
                agent_tools_url,
                template,
                fields,
                &person.name,
                auto_install,
            ) {
                Ok(item) => {
                    lib.save(&root_cfg.data_dir);
                    if item.auto_install && crate::desk::SUITE_APP_IDS.contains(&item.id.as_str()) {
                        let _ = crate::desk::mark_installed(&root_cfg.data_dir, &item.id);
                    }
                    respond_json(stream, 200, &json!({ "item": item.to_json() }))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/security") => {
            let (ok, len, head) = tripwire::check_log_integrity(&root_cfg.data_dir);
            let mut events = tripwire::events_for(&root_cfg.data_dir, &person.id, 60);
            events.extend(tripwire::set_aside_for_admin(&root_cfg.data_dir, &person.id, 20));
            events.sort_by_key(|e| std::cmp::Reverse(e["ts"].as_u64().unwrap_or(0)));
            let now = records::now_millis();
            let day: Vec<&Value> = events
                .iter()
                .filter(|e| now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) < 86_400_000)
                .collect();
            let policy = tripwire::load_policy(&root_cfg.data_dir);
            let local = admin_local_or_auth(state, req, principal, auth_enforced);
            respond_json(
                stream,
                200,
                &json!({
                    "armed": tripwire::armed_traps(),
                    "events": events,
                    "last_24h": {
                        "events": day.len(),
                        "critical": day.iter().filter(|e| e["severity"] == "critical").count(),
                        "blocked": day.iter().filter(|e| matches!(e["action"].as_str(), Some("blocked" | "stopped run" | "banned" | "refused" | "held"))).count(),
                    },
                    "log": {"verified": ok, "length": len, "head_hash": head},
                    "bans": state.tripwire.bans_json(),
                    "policy": {
                        "allow_hosts": policy.allow_hosts,
                        "block_hosts": policy.block_hosts,
                        "allow_private_env": std::env::var("ERGON_FETCH_ALLOW_PRIVATE").map(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true")).unwrap_or(false),
                    },
                    "can_edit": local,
                }),
            )
        }
        ("POST", "/api/security/policy") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "security settings can only be changed from this machine or by an authenticated admin"}),
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if let Some(ip) = parsed["unban"].as_str() {
                return Some(match ip.trim().parse::<std::net::IpAddr>() {
                    Ok(ip) => respond_json(stream, 200, &json!({"unbanned": state.tripwire.unban(ip), "bans": state.tripwire.bans_json()})),
                    Err(_) => respond_err(stream, 400, "unban needs an IP address"),
                });
            }
            let list = parsed["list"].as_str().unwrap_or("");
            let host = parsed["host"].as_str().unwrap_or("");
            let add = parsed["add"].as_bool().unwrap_or(true);
            match tripwire::update_policy(&root_cfg.data_dir, list, host, add) {
                Ok(p) => respond_json(stream, 200, &json!({"policy": {"allow_hosts": p.allow_hosts, "block_hosts": p.block_hosts}})),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET", "/api/backups") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "backups can only be managed directly from this machine or by an authenticated admin"}),
                ));
            }
            let bcfg = backup::load_backup_config(&root_cfg.data_dir);
            let bst = backup::load_backup_state(&root_cfg.data_dir);
            let local_dir = bcfg.effective_local_dir(&root_cfg.data_dir);
            let backups: Vec<Value> = backup::list_backups(&local_dir)
                .iter()
                .map(backup::BackupListEntry::to_json)
                .collect();
            respond_json(
                stream,
                200,
                &json!({
                    "config": bcfg.to_json(&root_cfg.data_dir),
                    "state": bst.to_json(),
                    "backups": backups,
                    "can_edit": true,
                }),
            )
        }
        ("POST", "/api/backups/config") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "backup settings can only be changed directly from this machine or by an authenticated admin"}),
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "backup config body must be a JSON object"));
            }
            match backup::update_backup_config_from_json(&root_cfg.data_dir, &parsed) {
                Ok(bcfg) => respond_json(
                    stream,
                    200,
                    &json!({
                        "ok": true,
                        "config": bcfg.to_json(&root_cfg.data_dir),
                    }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", "/api/backups/run") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "running backups is only allowed directly from this machine or by an authenticated admin"}),
                ));
            }
            let _guard = state.backup_lock.lock().unwrap_or_else(|p| p.into_inner());
            let bcfg = backup::load_backup_config(&root_cfg.data_dir);
            match backup::run_backup_with_config(&root_cfg.data_dir, &bcfg, None) {
                Ok(report) => {
                    let local_dir = bcfg.effective_local_dir(&root_cfg.data_dir);
                    let backups: Vec<Value> = backup::list_backups(&local_dir)
                        .iter()
                        .map(backup::BackupListEntry::to_json)
                        .collect();
                    let bst = backup::load_backup_state(&root_cfg.data_dir);
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "backup": report.to_json(),
                            "state": bst.to_json(),
                            "backups": backups,
                        }),
                    )
                }
                Err(e) => respond_err(stream, 500, &e),
            }
        }
        ("GET", "/api/backups/download") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "downloading backups is only allowed directly from this machine or by an authenticated admin"}),
                ));
            }
            let Some(name) = query_param(&req.query, "name").filter(|s| !s.is_empty()) else {
                return Some(respond_err(stream, 400, "missing required query parameter 'name'"));
            };
            let bcfg = backup::load_backup_config(&root_cfg.data_dir);
            let local_dir = bcfg.effective_local_dir(&root_cfg.data_dir);
            let resolved = match backup::resolve_confined_backup_path(&local_dir, &name) {
                Ok(p) => p,
                Err(e) => {
                    let code = if e.contains("not found") || e.contains("does not exist") {
                        404
                    } else {
                        403
                    };
                    return Some(respond_err(stream, code, &e));
                }
            };
            // Streamed from disk: a backup can be many GB.
            let (mut file, len) = match std::fs::File::open(&resolved)
                .and_then(|f| f.metadata().map(|m| (f, m.len())))
            {
                Ok(v) => v,
                Err(_) => return Some(respond_err(stream, 404, "backup archive not found")),
            };
            let Ok(sha) = backup::backup_sha256(&resolved) else {
                return Some(respond_err(stream, 404, "backup archive not found"));
            };
            let headers = vec![
                ("X-Content-Type-Options", "nosniff".to_string()),
                (
                    "Content-Disposition",
                    format!("attachment; filename=\"{name}\""),
                ),
                ("X-Ergon-Backup-SHA256", sha),
            ];
            respond_head(stream, 200, "application/zip", len as usize, &headers)
                .and_then(|_| std::io::copy(&mut file, stream).map(|_| ()))
                .and_then(|_| std::io::Write::flush(stream))
        }
        ("POST", "/api/backups/restore") => {
            if !admin_local_or_auth(state, req, principal, auth_enforced) {
                return Some(respond_json(
                    stream,
                    403,
                    &json!({"error": "restoring backups is only allowed directly from this machine or by an authenticated admin"}),
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let name = parsed["name"].as_str().unwrap_or("").trim();
            if name.is_empty() {
                return Some(respond_err(stream, 400, "restore requires backup 'name'"));
            }
            if !parsed["confirm"].as_bool().unwrap_or(false) {
                return Some(respond_err(
                    stream,
                    400,
                    "restore requires explicit confirmation (\"confirm\": true)",
                ));
            }
            if RUNS_IN_FLIGHT.load(std::sync::atomic::Ordering::SeqCst) > 0 {
                return Some(respond_err(
                    stream,
                    409,
                    "a task is still running; wait for it to finish before restoring a backup",
                ));
            }
            let bcfg = backup::load_backup_config(&root_cfg.data_dir);
            let local_dir = bcfg.effective_local_dir(&root_cfg.data_dir);
            let resolved = match backup::resolve_confined_backup_path(&local_dir, name) {
                Ok(p) => p,
                Err(e) => {
                    let code = if e.contains("not found") || e.contains("does not exist") {
                        404
                    } else {
                        403
                    };
                    return Some(respond_err(stream, code, &e));
                }
            };
            let _guard = state.backup_lock.lock().unwrap_or_else(|p| p.into_inner());
            match crate::it_desk::restore_from_backup(&resolved, &root_cfg.data_dir, true) {
                Ok(summary) => {
                    reload_state_after_restore(state);
                    let next_cfg = backup::load_backup_config(&root_cfg.data_dir);
                    let next_dir = next_cfg.effective_local_dir(&root_cfg.data_dir);
                    let backups: Vec<Value> = backup::list_backups(&next_dir)
                        .iter()
                        .map(backup::BackupListEntry::to_json)
                        .collect();
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "restore": summary.to_json(),
                            "backups": backups,
                        }),
                    )
                }
                Err(e) => {
                    let status = if e.contains("failed verification") {
                        400
                    } else {
                        500
                    };
                    respond_err(stream, status, &e)
                }
            }
        }
        ("GET", "/api/diagnostics/summary") => {
            let model_configured = {
                let live = state.model_cfg.lock().unwrap();
                crate::model_configured_for(&live.model_base_url, live.api_key.is_some())
            };
            let uptime = state.started_at.elapsed().as_secs();
            respond_json(
                stream,
                200,
                &logging::diagnostic_summary_json(root_cfg, uptime, model_configured),
            )
        }
        ("GET", "/api/diagnostics/bundle") => {
            let live_meta = {
                let live = state.model_cfg.lock().unwrap();
                (
                    crate::model_configured_for(&live.model_base_url, live.api_key.is_some()),
                    live.model_id.clone(),
                    is_loopback_url(&live.model_base_url),
                )
            };
            let uptime = state.started_at.elapsed().as_secs();
            logging::info(
                "ergon::diagnostics",
                &format!("generating IT diagnostic bundle for workspace '{}'", person.id),
            );
            match logging::build_diagnostic_bundle_zip(
                root_cfg,
                uptime,
                state.scheduler_enabled,
                Some(live_meta),
            ) {
                Ok(res) => {
                    let headers = vec![
                        ("X-Content-Type-Options", "nosniff".to_string()),
                        ("Cache-Control", "no-store".to_string()),
                        (
                            "Content-Disposition",
                            format!("attachment; filename=\"{}\"", res.filename),
                        ),
                        ("X-Ergon-Diagnostics-SHA256", res.sha256),
                        ("X-Ergon-Diagnostics-Logs", res.log_files.to_string()),
                        ("X-Ergon-Diagnostics-Crashes", res.crash_reports.to_string()),
                    ];
                    respond_bytes(stream, 200, "application/zip", &res.zip_bytes, &headers)
                }
                Err(e) => {
                    logging::error("ergon::diagnostics", &format!("failed to build diagnostic bundle: {e}"));
                    respond_err(stream, 500, &format!("could not build diagnostic bundle: {e}"))
                }
            }
        }
        ("GET", "/api/help/config") => {
            let local = admin_local_or_auth(state, req, principal, auth_enforced);
            respond_json(
                stream,
                200,
                &logging::help_config_json(&root_cfg.data_dir, &runtime.cfg.data_dir, local),
            )
        }
        ("PUT", "/api/help/config") | ("POST", "/api/help/config") => {
            let local = admin_local_or_auth(state, req, principal, auth_enforced);
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            if let Some(done) = parsed["onboarding_completed"].as_bool() {
                if let Err(e) = logging::save_help_prefs(&runtime.cfg.data_dir, done) {
                    return Some(respond_err(stream, 500, &e));
                }
            }
            if let Some(contact_obj) = parsed.get("admin_contact").and_then(|v| v.as_object()) {
                if !local {
                    return Some(respond_json(
                        stream,
                        403,
                        &json!({"error": "admin contact settings can only be changed from this machine, not through a shared address"}),
                    ));
                }
                let current = logging::load_admin_contact(&root_cfg.data_dir);
                let name = contact_obj
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current.name);
                let email = contact_obj
                    .get("email")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current.email);
                let phone = contact_obj
                    .get("phone")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current.phone);
                let channel_url = contact_obj
                    .get("channel_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current.channel_url);
                let notes = contact_obj
                    .get("notes")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&current.notes);
                if let Err(e) = logging::save_admin_contact(
                    &root_cfg.data_dir,
                    name,
                    email,
                    phone,
                    channel_url,
                    notes,
                ) {
                    return Some(respond_err(stream, 400, &e));
                }
            }
            respond_json(
                stream,
                200,
                &logging::help_config_json(&root_cfg.data_dir, &runtime.cfg.data_dir, local),
            )
        }
        // -------------------------------------------------------------------
        // Desktop / Workstation Control + Admin Remote Control
        // -------------------------------------------------------------------
        ("GET", "/api/desktop/nodes") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            let nodes: Vec<Value> = desktop_control::list_nodes_for(&root_cfg.data_dir, &person.id, is_admin)
                .into_iter()
                .map(|n| n.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "nodes": nodes }))
        }
        ("POST", "/api/desktop/pair-token") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            let parsed: Value = if req.body.iter().all(u8::is_ascii_whitespace) {
                json!({})
            } else {
                serde_json::from_slice(&req.body).unwrap_or(Value::Null)
            };
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            let owner = parsed["owner_person_id"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&person.id);
            if owner != person.id && !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: only admins can mint pairing tokens for another employee",
                ));
            }
            let label = parsed["label"]
                .as_str()
                .or_else(|| parsed["name"].as_str())
                .unwrap_or("");
            let expires_secs = parsed["expires_secs"].as_u64();
            match desktop_control::mint_pair_token(
                &root_cfg.data_dir,
                owner,
                &person.id,
                label,
                expires_secs,
            ) {
                Ok(mut v) => {
                    // With the address the person reached Ergon on, the one line Ergon-Setup.exe takes.
                    if let (Some(hub), Ok(id)) = (parsed["hub_url"].as_str(), crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir)) {
                        let line = desktop_control::pairing_code(hub, v["token"].as_str().unwrap_or(""), &id.ed25519_pubkey_hex, None);
                        v["pairing_code"] = line.into();
                    }
                    respond_json(stream, 201, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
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
                Ok(node) => match live::take(format!("node:{}", node.id)) {
                    Ok(_place) => crate::remote_tunnel::upgrade_and_serve_tunnel_io_with_nonce(
                        ServerTunnelIo(stream),
                        &ws_key,
                        &nonce,
                        root_cfg.data_dir.clone(),
                        node,
                        Some(state.events.clone()),
                        e2ee_pub.as_deref(),
                    ),
                    Err((status, msg)) => respond_err(stream, status, msg),
                },
                Err(msg) => respond_err(stream, 401, &msg),
            }
        }
        ("POST", "/api/desktop/pair") => {
            if !desktop_pair_rate_allowed(client_ip) {
                return Some(respond_err(
                    stream,
                    429,
                    "too many desktop pairing attempts; try again in a minute",
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            let token = parsed["token"].as_str().unwrap_or("");
            let name = parsed["name"].as_str().unwrap_or("");
            let os = parsed["os"].as_str().unwrap_or("");
            let arch = parsed["arch"].as_str().unwrap_or("");
            let driver = parsed["driver"].as_str();
            let pubkey_hex = parsed["pubkey_hex"]
                .as_str()
                .or_else(|| parsed["ed25519_pubkey_hex"].as_str());
            let x25519_pubkey_hex = parsed["x25519_pubkey_hex"].as_str();
            let hub_id = crate::remote_tunnel::load_or_init_hub_identity(&root_cfg.data_dir).ok();
            match desktop_control::pair_node_with_keys(
                &root_cfg.data_dir,
                token,
                name,
                os,
                arch,
                driver,
                pubkey_hex,
                x25519_pubkey_hex,
            ) {
                Ok(node) => respond_json(
                    stream,
                    201,
                    &json!({
                        "ok": true,
                        "node": node.to_json(),
                        "hub_pubkey_hex": hub_id.as_ref().map(|h| h.ed25519_pubkey_hex.as_str()),
                        "hub_fingerprint": hub_id.as_ref().map(|h| h.fingerprint.as_str()),
                    }),
                ),
                Err(e) => respond_err(stream, e.status_code(), e.message()),
            }
        }
        ("GET", "/api/desktop/live") => respond_json(stream, 200, &desktop_control::live_frame(&person.id)),
        ("GET", "/api/desktop/sessions") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view desktop remote sessions",
                ));
            }
            respond_json(
                stream,
                200,
                &desktop_control::get_sessions_and_audit(&root_cfg.data_dir),
            )
        }
        ("GET", path) if path.starts_with("/api/desktop/nodes/") && path.ends_with("/screen") => {
            let node_id = path
                .strip_prefix("/api/desktop/nodes/")
                .and_then(|s| s.strip_suffix("/screen"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            match desktop_control::execute_desktop_action(
                &root_cfg.data_dir,
                &person.id,
                is_admin,
                Some(node_id),
                "view_screen",
                &json!({}),
            ) {
                Ok(out) => {
                    let ts_ms = records::now_millis();
                    state.events.publish(
                        "desktop_action",
                        &out.owner_person_id,
                        "",
                        "",
                        json!({
                            "node_id": out.node_id,
                            "action": "view_screen",
                            "actor_person_id": person.id,
                            "is_admin_remote": out.is_admin_remote,
                            "audit_seq": out.audit_seq,
                            "ts_ms": ts_ms,
                        }),
                    );
                    let mut resp = out.result.clone();
                    if let Some(obj) = resp.as_object_mut() {
                        obj.insert("ok".to_string(), json!(true));
                        obj.insert("node_id".to_string(), json!(out.node_id));
                        obj.insert("owner_person_id".to_string(), json!(out.owner_person_id));
                        obj.insert("is_admin_remote".to_string(), json!(out.is_admin_remote));
                        obj.insert("audit_seq".to_string(), json!(out.audit_seq));
                        obj.insert("ts_ms".to_string(), json!(ts_ms));
                        obj.insert("result".to_string(), out.result);
                    }
                    respond_json(stream, 200, &resp)
                }
                Err(e) => respond_err(stream, e.status_code(), e.message()),
            }
        }
        ("POST", path) if path.starts_with("/api/desktop/nodes/") && path.ends_with("/action") => {
            let node_id = path
                .strip_prefix("/api/desktop/nodes/")
                .and_then(|s| s.strip_suffix("/action"))
                .unwrap_or("")
                .trim();
            if node_id.is_empty() {
                return Some(respond_err(stream, 400, "node id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let Some(action) = parsed["action"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Some(respond_err(stream, 400, "action is required"));
            };
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            match desktop_control::execute_desktop_action(
                &root_cfg.data_dir,
                &person.id,
                is_admin,
                Some(node_id),
                action,
                &parsed,
            ) {
                Ok(out) => {
                    let ts_ms = records::now_millis();
                    state.events.publish(
                        "desktop_action",
                        &out.owner_person_id,
                        "",
                        "",
                        json!({
                            "node_id": out.node_id,
                            "action": out.action,
                            "actor_person_id": person.id,
                            "is_admin_remote": out.is_admin_remote,
                            "audit_seq": out.audit_seq,
                            "ts_ms": ts_ms,
                        }),
                    );
                    respond_json(
                        stream,
                        200,
                        &json!({
                            "ok": true,
                            "node_id": out.node_id,
                            "owner_person_id": out.owner_person_id,
                            "action": out.action,
                            "is_admin_remote": out.is_admin_remote,
                            "audit_seq": out.audit_seq,
                            "result": out.result,
                            "ts_ms": ts_ms,
                        }),
                    )
                }
                Err(e) => respond_err(stream, e.status_code(), e.message()),
            }
        }
        // -------------------------------------------------------------------
        // Employee Support Tickets & Management Hub + Support Agent
        // -------------------------------------------------------------------
        ("GET", "/api/support/tickets") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            let scope_mine = query_param(&req.query, "scope").as_deref() == Some("mine");
            let tickets: Vec<Value> = support_tickets::list_tickets(
                &root_cfg.data_dir,
                &person.id,
                is_admin && !scope_mine,
            )
            .into_iter()
            .map(|t| t.to_json())
            .collect();
            respond_json(stream, 200, &json!({ "ok": true, "tickets": tickets }))
        }
        ("POST", "/api/support/tickets") => {
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            match support_tickets::create_ticket(
                &root_cfg.data_dir,
                &runtime.cfg.data_dir,
                &person.id,
                &person.name,
                &parsed,
            ) {
                Ok((ticket, deduplicated)) => respond_json(
                    stream,
                    if deduplicated { 200 } else { 201 },
                    &json!({
                        "ok": true,
                        "deduplicated": deduplicated,
                        "ticket": ticket.to_json(),
                    }),
                ),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("POST", path)
            if path.starts_with("/api/support/tickets/") && path.ends_with("/comment") =>
        {
            let ticket_id = path
                .strip_prefix("/api/support/tickets/")
                .and_then(|s| s.strip_suffix("/comment"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let body_txt = parsed["body"]
                .as_str()
                .or_else(|| parsed["comment"].as_str())
                .unwrap_or("");
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            match support_tickets::add_comment(
                &root_cfg.data_dir,
                ticket_id,
                &person.id,
                &person.name,
                is_admin,
                body_txt,
            ) {
                Ok(t) => respond_json(stream, 200, &json!({ "ok": true, "ticket": t.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        #[cfg(feature = "management")]
        ("POST", "/api/management/tickets/ingest") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            let hub_secret = std::env::var("ERGON_SUPPORT_HUB_SECRET")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(ref secret) = hub_secret {
                let sig_ok = req.hook_signature.as_deref().is_some_and(|sig| {
                    support_tickets::verify_hub_signature_with_replay(
                        secret,
                        sig,
                        req.hook_timestamp.as_deref(),
                        req.hook_delivery.as_deref(),
                        &req.body,
                    )
                });
                if !sig_ok && !is_admin {
                    return Some(respond_err(
                        stream,
                        401,
                        "unauthorized: missing, expired, replayed, or invalid X-Ergon-Signature",
                    ));
                }
            } else if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to ingest management tickets",
                ));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            if !parsed.is_object() {
                return Some(respond_err(stream, 400, "JSON object body is required"));
            }
            match support_tickets::ingest_ticket(&root_cfg.data_dir, &parsed) {
                Ok((t, deduplicated)) => {
                    // A customer's box sends its accepted Ergon-level fixes here; this hub is the one that holds the token.
                    if !deduplicated && t.idempotency_key.starts_with("improve-") {
                        let (key, title, text) = (t.idempotency_key.clone(), t.title.clone(), t.description.clone());
                        std::thread::spawn(move || {
                            let _ = crate::improve::file_fix(&key, &title, &text, &[]);
                        });
                    }
                    respond_json(
                        stream,
                        if deduplicated { 200 } else { 201 },
                        &json!({
                            "ok": true,
                            "deduplicated": deduplicated,
                            "ticket": t.to_json(),
                        }),
                    )
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        #[cfg(feature = "management")]
        ("GET", "/api/management/tickets") => {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to view management tickets",
                ));
            }
            let tickets: Vec<Value> = support_tickets::list_tickets(&root_cfg.data_dir, &person.id, true)
                .into_iter()
                .map(|t| t.to_json())
                .collect();
            respond_json(stream, 200, &json!({ "ok": true, "tickets": tickets }))
        }
        #[cfg(feature = "management")]
        ("POST", path)
            if path.starts_with("/api/management/tickets/") && path.ends_with("/resolve") =>
        {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to resolve management tickets",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/resolve"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            let parsed: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            let resolution = parsed["resolution"].as_str().unwrap_or("");
            match support_tickets::resolve_ticket(&root_cfg.data_dir, ticket_id, &person.id, resolution) {
                Ok(t) => respond_json(stream, 200, &json!({ "ok": true, "ticket": t.to_json() })),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        #[cfg(feature = "management")]
        ("POST", path)
            if path.starts_with("/api/management/tickets/")
                && path.ends_with("/run-support-agent") =>
        {
            let is_admin = if auth_enforced {
                principal.is_some_and(|p| p.role.is_admin())
            } else {
                admin_local_or_auth(state, req, principal, auth_enforced)
                    && desktop_control::is_caller_admin(&root_cfg.data_dir, &person.id)
            };
            if !is_admin {
                return Some(respond_err(
                    stream,
                    403,
                    "forbidden: admin role required to run support agent",
                ));
            }
            let ticket_id = path
                .strip_prefix("/api/management/tickets/")
                .and_then(|s| s.strip_suffix("/run-support-agent"))
                .unwrap_or("")
                .trim();
            if ticket_id.is_empty() {
                return Some(respond_err(stream, 400, "ticket id is required"));
            }
            let eff_cfg = effective_cfg(state, runtime);
            match support_tickets::run_support_agent(
                &root_cfg.data_dir,
                &eff_cfg,
                ticket_id,
                &person.id,
                Some(&state.events),
            ) {
                Ok(res) => respond_json(stream, 200, &res),
                Err((status, msg)) => respond_err(stream, status, &msg),
            }
        }
        _ => return None,
    })
}

