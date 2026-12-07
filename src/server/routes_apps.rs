use super::*;

/// Company apps: the shared house style and kit, each app's page, and its one shared data document.
pub(super) fn try_route_apps(
    stream: &mut ConnStream,
    state: &AppState,
    req: &Request,
    person: &Person,
) -> Option<std::io::Result<()>> {
    let rest = req.path.strip_prefix("/api/company/")?;
    let root = &state.cfg.data_dir;
    let no_cache = ("Cache-Control", "no-cache".to_string());
    if let Some(file) = rest.strip_prefix("appkit/") {
        let (ct, body) = match file {
            "house.css" => ("text/css; charset=utf-8", crate::appkit::style(root)),
            "kit.js" => ("application/javascript; charset=utf-8", crate::appkit::KIT_JS.to_string()),
            _ => return None,
        };
        return Some(respond_bytes(stream, 200, ct, body.as_bytes(), &[no_cache, ("X-Content-Type-Options", "nosniff".to_string())]));
    }
    let (slug, tail) = rest.strip_prefix("apps/")?.split_once('/').unwrap_or((rest.strip_prefix("apps/")?, ""));
    let _ = person;
    Some(match (req.method.as_str(), tail) {
        ("GET", "") => match crate::appkit::page(root, slug, query_param(&req.query, "draft").is_some()) {
            Some(html) => respond_bytes(
                stream,
                200,
                "text/html; charset=utf-8",
                html.as_bytes(),
                &[
                    ("Content-Security-Policy", "default-src 'none'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'".to_string()),
                    ("X-Content-Type-Options", "nosniff".to_string()),
                    ("X-Frame-Options", "SAMEORIGIN".to_string()),
                    no_cache,
                ],
            ),
            None => respond_err(stream, 404, "no such app"),
        },
        ("GET", "data") => match crate::appkit::data_get(root, slug) {
            Some(v) => respond_json(stream, 200, &v),
            None => respond_err(stream, 404, "no such app"),
        },
        ("PUT", "data") => {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(Value::Null);
            match crate::appkit::data_put(root, slug, &body["data"], body["expected_revision"].as_u64().unwrap_or(u64::MAX)) {
                Ok(revision) => respond_json(stream, 200, &json!({ "revision": revision })),
                Err(e) => respond_err(stream, if e.starts_with("conflict") { 409 } else { 400 }, &e),
            }
        }
        _ => return None,
    })
}
