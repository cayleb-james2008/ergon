use super::*;
use crate::desk::{self, estimating, leads, mail, Mail};

fn demo_mode() -> bool {
    std::env::var("ERGON_DEMO_MODE").is_ok_and(|v| matches!(v.trim(), "1" | "true"))
}

/// Routes for the office desk: shared mail routing and automatic estimating.
pub(super) fn try_route_desk(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
    principal: Option<&auth::AuthPrincipal>,
    auth_enforced: bool,
) -> Option<std::io::Result<()>> {
    if !req.path.starts_with("/api/desk/") {
        return None;
    }
    let root = &state.cfg;
    // Allow static board page preview, setup, and demo seeding before desk is enabled;
    // all other /api/desk/* routes require the desk app to be installed or company/desk/ data on disk.
    let pre_install_route = matches!(
        (req.method.as_str(), req.path.as_str()),
        ("GET", "/api/desk/board/page")
            | ("GET" | "POST", "/api/desk/setup")
            | ("POST", "/api/desk/demo/seed")
    );
    if !pre_install_route && !desk::is_enabled(&root.data_dir, &[]) {
        return Some(respond_err(
            stream,
            404,
            "office desk is not installed for this company (install desk-suite from the Library)",
        ));
    }
    let is_admin = !auth_enforced || principal.is_some_and(|p| p.role.is_admin());
    let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
    // Estimates and orders: the estimator, project managers and admins.
    let sees_estimates = is_admin || principal.is_some_and(|p| p.role == auth::Role::Pm || p.home_person_id == desk::estimator_id(root));
    Some(match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/api/desk/board/page") => respond_bytes(
            stream,
            200,
            "text/html; charset=utf-8",
            desk::board::PAGE.as_bytes(),
            &[
                ("Content-Security-Policy", "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; img-src data:; base-uri 'none'; frame-ancestors 'self'".to_string()),
                ("X-Content-Type-Options", "nosniff".to_string()),
                ("X-Frame-Options", "SAMEORIGIN".to_string()),
            ],
        ),
        ("POST", "/api/desk/board/scan") => match desk::board::scan(root, body["image"].as_str().unwrap_or("")) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 400, &e),
        },
        ("GET", "/api/desk/board") => match desk::board::run(root, &person.id, &json!({"action": "get"})) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 400, &e),
        },
        ("POST", "/api/desk/board") => match desk::board::run(root, &person.id, &body) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, if e.starts_with("conflict") { 409 } else { 400 }, &e),
        },
        ("GET", "/api/desk/directory") => respond_json(stream, 200, &json!({"employees": mail::directory(root), "sees_estimates": sees_estimates, "me": principal.map_or(person.id.as_str(), |p| p.home_person_id.as_str())})),
        ("GET", "/api/desk/mail") => {
            let asked = query_param(&req.query, "as").unwrap_or_else(|| person.id.clone());
            let own = principal.map(|p| p.home_person_id.clone()).unwrap_or_else(|| person.id.clone());
            if auth_enforced && !is_admin && asked != own {
                return Some(respond_err(stream, 403, "forbidden: you can only read your own mail view"));
            }
            let audit = query_param(&req.query, "view").as_deref() == Some("audit");
            if audit && !is_admin {
                return Some(respond_err(stream, 403, "forbidden: only admins can audit the whole mail log"));
            }
            respond_json(stream, 200, &json!({"person": asked, "mail": mail::view_for(root, &asked, audit)}))
        }
        // Injecting a test email is for demos: admins always, anyone else only when the
        // server runs in demo mode.
        ("POST", "/api/desk/inbound") if auth_enforced && !is_admin && !demo_mode() => {
            respond_err(stream, 403, "forbidden: only admins can inject test mail (set ERGON_DEMO_MODE=1 for demos)")
        }
        ("POST", "/api/desk/inbound") => match Mail::from_json(&body) {
            Err(e) => respond_err(stream, 400, &e),
            Ok(m) => {
                let live_root = live_root_cfg(state);
                match desk::inbound(&live_root, &m) {
                    Ok(v) => respond_json(stream, 201, &v),
                    Err(e) => respond_err(stream, 400, &e),
                }
            }
        },
        // Real incoming mail from each person's connected Outlook: admins only.
        ("GET", "/api/desk/inbox") if is_admin => respond_json(stream, 200, &desk::inbox::status(root)),
        ("POST", "/api/desk/inbox") if is_admin => match desk::inbox::set_enabled(root, body["enabled"] == true) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 500, &e),
        },
        ("POST", "/api/desk/inbox/check") if is_admin => {
            let people = state.people.read().unwrap_or_else(|p| p.into_inner()).people.clone();
            let live_root = live_root_cfg(state);
            match desk::inbox::poll(&live_root, &people) {
                Ok(v) => respond_json(stream, 200, &json!({"routed": v})),
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        ("GET" | "POST", "/api/desk/inbox" | "/api/desk/inbox/check") => respond_err(stream, 403, "forbidden: only admins can manage inbox routing"),
        // Replies go out only after approval unless an admin deliberately switches to auto-send.
        ("POST", "/api/desk/estimating/mode") if !is_admin => respond_err(stream, 403, "forbidden: only admins can change how estimate replies are sent"),
        ("POST", "/api/desk/estimating/mode") => match estimating::set_mode(root, body["mode"].as_str().unwrap_or(""), body["confirm"] == true) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 400, &e),
        },
        // Setting up the desk for a real company: who estimates, the price list, who handles what.
        ("GET" | "POST", "/api/desk/setup" | "/api/desk/handles") if !is_admin => respond_err(stream, 403, "forbidden: only admins can set up the office desk"),
        ("GET", "/api/desk/setup") => respond_json(stream, 200, &estimating::setup_view(root)),
        ("POST", "/api/desk/setup") => match desk::estimator_cfg_for(root, body["estimator"].as_str().unwrap_or("")) {
            Err(_) => respond_err(stream, 400, "pick who prices change requests"),
            Ok(est) => match estimating::setup(root, &est, &body) {
                Ok(v) => {
                    let _ = desk::mark_installed(&root.data_dir, "desk-suite");
                    respond_json(stream, 200, &v)
                }
                Err(e) => respond_err(stream, 400, &e),
            },
        },
        ("POST", "/api/desk/handles") => match mail::set_handles(root, body["id"].as_str().unwrap_or(""), body["area"].as_str().unwrap_or(""), body["duties"].as_str().unwrap_or("")) {
            Ok(v) => respond_json(stream, 200, &v),
            Err(e) => respond_err(stream, 400, &e),
        },
        ("POST", "/api/desk/contracts") if auth_enforced && !is_admin && !principal.is_some_and(|p| p.home_person_id == desk::estimator_id(root)) => {
            respond_err(stream, 403, "forbidden: only the estimator and admins can add customer jobs")
        }
        ("POST", "/api/desk/contracts") => match estimating::add_contract(root, &body) {
            Ok(v) => respond_json(stream, 201, &v),
            Err(e) => respond_err(stream, 400, &e),
        },
        // Prices and customer contracts: the estimator, project managers and admins.
        ("POST", "/api/desk/orders") if !is_admin => respond_err(stream, 403, "forbidden: only admins can start an order by hand"),
        ("POST", "/api/desk/orders") => respond_json(stream, 200, &json!({"outcome": desk::orders::hand_off(root, body["contract_id"].as_str().unwrap_or(""))})),
        ("GET", "/api/desk/estimates" | "/api/desk/orders") if !sees_estimates => {
            respond_err(stream, 403, "forbidden: estimates are limited to the estimator, project managers and admins")
        }
        ("GET", "/api/desk/orders") => respond_json(stream, 200, &desk::orders::list(root)),
        ("GET", "/api/desk/estimates") => match desk::estimator_cfg(root) {
            Ok(est) => respond_json(stream, 200, &estimating::list(root, &est)),
            // No estimator yet is the normal state of a new company, not an error.
            Err(_) => respond_json(stream, 200, &json!({"cases": [], "contracts": {}, "config": null})),
        },
        ("GET", "/api/desk/leads") if !sees_estimates => respond_err(stream, 403, "forbidden: leads are for the estimator, project managers and admins"),
        ("GET", "/api/desk/leads") => {
            if let Ok(est) = desk::estimator_cfg(root) {
                leads::refresh(root, &est);
            }
            respond_json(stream, 200, &json!({"leads": leads::cases(root)}))
        }
        ("POST", "/api/desk/demo/seed") if is_admin => {
            if let Err(e) = mail::seed_demo(root) {
                return Some(respond_err(stream, 500, &e));
            }
            // With sign-in on, give each demo employee a login whose role fits the job, so the
            // demo can be driven as that person. The password is the one the presenter supplies.
            if let Some(pw) = body["demo_password"].as_str().filter(|_| auth_enforced) {
                for emp in mail::directory(root) {
                    let id = emp["id"].as_str().unwrap_or("");
                    let role = match id {
                        "joe-marino" => "ae",
                        "dana-whitfield" => "pm",
                        "lena-ortiz" => "office",
                        _ => "installer",
                    };
                    if state.auth.find_by_username(id).is_some() {
                        continue;
                    }
                    if let Err((_, e)) = state.auth.create_user(id, pw, role, emp["name"].as_str(), emp["email"].as_str(), &state.people, root) {
                        return Some(respond_err(stream, 400, &e));
                    }
                }
            }
            for emp in mail::directory(root) {
                let exists = state.people.read().unwrap().people.iter().any(|p| p.id == emp["id"].as_str().unwrap_or(""));
                if !exists {
                    let p = {
                        let mut people = state.people.write().unwrap();
                        let p = people.add(emp["name"].as_str().unwrap_or(""), emp["role"].as_str().unwrap_or(""));
                        people.save(root);
                        p
                    };
                    let _ = runtime_for(state, &p);
                }
            }
            let est = match desk::estimator_cfg_for(root, "dana-whitfield") {
                Ok(c) => c,
                Err(e) => return Some(respond_err(stream, 500, &e)),
            };
            let seeded = estimating::seed_demo(root, &est, &body["smtp"]).and_then(|cfg| match body["portal_url"].as_str() {
                Some(u) => leads::seed_demo(root, &est, u).map(|_| cfg),
                None => Ok(cfg),
            });
            // Change packets (quote, manufacturer, customer in one yes) only when a manufacturer page is named.
            let seeded = seeded.and_then(|cfg| match body["manufacturer_url"].as_str() {
                Some(u) => estimating::seed_manufacturer(root, &est, u).map(|_| cfg),
                None => Ok(cfg),
            });
            match seeded {
                Ok(cfg) => {
                    let _ = desk::mark_installed(&root.data_dir, "desk-suite");
                    respond_json(stream, 201, &json!({"seeded": true, "estimating": cfg}))
                }
                Err(e) => respond_err(stream, 400, &e),
            }
        }
        _ => respond_err(stream, 404, "not found"),
    })
}
