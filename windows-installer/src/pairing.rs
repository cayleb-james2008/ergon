//! Everything an employee can paste into the installer, reduced to one verified
//! hub address, pairing token and (optional) pinned hub key.
//!
//! Accepted input, in any of the three setup fields:
//! * a pairing code from the console: `ergonpair1.<base64url JSON>` (carries all three)
//! * an installer link from the console (`.../api/install/...?token=ergd_...`)
//! * a link that wraps either of those (mail scanners, Google, Outlook Safe Links, chat apps)
//! * a bare hub address (`http://10.0.0.5:8473`) or a bare token (`ergd_...`)
//!
//! Anything else (a Gmail page, a file path, a half-copied key) is rejected with a
//! message that says what was pasted and what is needed instead.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{json, Value};
use url::Url;

pub const CODE_PREFIX: &str = "ergonpair1.";
const MAX_UNWRAP_DEPTH: usize = 5;
const WRAPPER_PARAMS: &[&str] = &[
    "q",
    "url",
    "u",
    "target",
    "dest",
    "destination",
    "redirect",
    "redirect_url",
    "redirect_uri",
    "link",
    "continue",
    "next",
    "r",
    "to",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairing {
    pub hub_url: String,
    pub token: String,
    pub hub_pubkey_hex: String,
    /// The company network (Headscale) the hub sits on, and a one-time key to join it.
    pub net_server: String,
    pub net_key: String,
}

/// Builds the one-string pairing code (used by tests; the hub has its own encoder).
#[allow(dead_code)]
pub fn encode_code(p: &Pairing) -> String {
    let body = json!({"v": 1, "hub": p.hub_url, "token": p.token, "key": p.hub_pubkey_hex});
    format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(body.to_string()))
}

fn is_hex64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_token(s: &str) -> bool {
    s.starts_with("ergd_")
        && s.len() >= 12
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Strips whitespace, quotes and angle brackets that mail clients and chat apps add.
fn clean(raw: &str) -> String {
    let s: String = raw.chars().filter(|c| !c.is_whitespace()).collect();
    s.trim_matches(|c| matches!(c, '"' | '\'' | '<' | '>' | '`' | '(' | ')' | ',' | ';'))
        .to_string()
}

fn describe(s: &str) -> String {
    let t: String = s.chars().take(60).collect();
    if s.chars().count() > 60 {
        format!("{t}...")
    } else {
        t
    }
}

fn host_is_consumer_web(host: &str) -> Option<&'static str> {
    let h = host.to_ascii_lowercase();
    let ends = |d: &str| h == d || h.ends_with(&format!(".{d}"));
    if ends("google.com") || ends("gmail.com") || ends("googleusercontent.com") {
        Some("a Google/Gmail link")
    } else if ends("outlook.com")
        || ends("office.com")
        || ends("live.com")
        || ends("protection.outlook.com")
    {
        Some("an Outlook/Microsoft link")
    } else {
        None
    }
}

fn origin_of(u: &Url) -> Result<String, String> {
    if !matches!(u.scheme(), "http" | "https") {
        return Err(format!(
            "the address must start with http:// or https:// (got '{}://')",
            u.scheme()
        ));
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("the hub address must not contain a user name or password".to_string());
    }
    let host = u.host_str().ok_or("the hub address has no host name")?;
    let mut out = format!(
        "{}://{}",
        u.scheme(),
        if host.contains(':') {
            format!("[{host}]")
        } else {
            host.to_string()
        }
    );
    if let Some(p) = u.port() {
        out.push_str(&format!(":{p}"));
    }
    Ok(out)
}

fn is_hub_path(path: &str) -> bool {
    let p = path.trim_end_matches('/');
    p.is_empty()
        || p == "/manage"
        || p.starts_with("/api/install/")
        || p == "/pair"
        || p == "/api/desktop/pair"
}

fn parse_url_input(raw: &str, depth: usize, out: &mut Pairing) -> Result<(), String> {
    if depth > MAX_UNWRAP_DEPTH {
        return Err(
            "the pasted link is wrapped too many times to find the hub address".to_string(),
        );
    }
    let u = Url::parse(raw)
        .map_err(|e| format!("'{}' is not a valid web address ({e})", describe(raw)))?;
    // An installer link carries the token itself.
    let token_q = u
        .query_pairs()
        .find(|(k, _)| k == "token")
        .map(|(_, v)| v.to_string());
    let hub_q = u
        .query_pairs()
        .find(|(k, _)| k == "hub")
        .map(|(_, v)| v.to_string());
    let host = u.host_str().unwrap_or("").to_string();
    if let Some(t) = token_q.as_deref().map(clean).filter(|t| is_token(t)) {
        if is_hub_path(u.path()) {
            out.token = t;
            if let Some(h) = hub_q
                .as_deref()
                .map(clean)
                .filter(|h| h.starts_with("http"))
            {
                out.hub_url =
                    origin_of(&Url::parse(&h).map_err(|e| format!("bad hub= value: {e}"))?)?;
            } else {
                out.hub_url = origin_of(&u)?;
            }
            return Ok(());
        }
    }
    // A wrapper (mail scanner, redirector): follow the inner link.
    for (k, v) in u.query_pairs() {
        if WRAPPER_PARAMS.contains(&k.as_ref()) {
            let inner = clean(&v);
            if inner.starts_with("http://")
                || inner.starts_with("https://")
                || inner.starts_with(CODE_PREFIX)
            {
                return parse_input(&inner, depth + 1, out);
            }
        }
    }
    if let Some(what) = host_is_consumer_web(&host) {
        return Err(format!(
            "this is {what} ({host}), not your Ergon hub. Open the pairing message again and copy the pairing code (it starts with \"{CODE_PREFIX}\"), not the link to the page."
        ));
    }
    if !is_hub_path(u.path()) && token_q.is_none() {
        return Err(format!(
            "'{}' is a web page address, not an Ergon hub address. Paste the pairing code from the console (starts with \"{CODE_PREFIX}\"), or just the hub address such as http://10.0.0.5:8473",
            describe(raw)
        ));
    }
    out.hub_url = origin_of(&u)?;
    Ok(())
}

fn parse_code(code: &str, out: &mut Pairing) -> Result<(), String> {
    let body = code.strip_prefix(CODE_PREFIX).unwrap_or(code);
    // A cut-off code fails to decode or to parse, depending on where it was cut: one message for both.
    let damaged = || "the pairing code is damaged (it was cut off or changed while copying). Copy it again, the whole line".to_string();
    let bytes = URL_SAFE_NO_PAD.decode(body.trim_end_matches('=')).map_err(|_| damaged())?;
    let v: Value = serde_json::from_slice(&bytes).map_err(|_| damaged())?;
    if v["v"].as_u64() != Some(1) {
        return Err(
            "this pairing code is from a newer Ergon console; download the latest Ergon-Setup.exe"
                .to_string(),
        );
    }
    let hub = v["hub"].as_str().unwrap_or("").trim();
    let token = v["token"].as_str().unwrap_or("").trim();
    let key = v["key"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    if hub.is_empty() || token.is_empty() {
        return Err("the pairing code does not contain a hub address and token".to_string());
    }
    if !is_token(token) {
        return Err("the pairing code contains a malformed token".to_string());
    }
    if !key.is_empty() && !is_hex64(&key) {
        return Err("the pairing code contains a malformed hub key".to_string());
    }
    out.hub_url = origin_of(
        &Url::parse(hub).map_err(|e| format!("the pairing code has a bad hub address: {e}"))?,
    )?;
    out.token = token.to_string();
    out.hub_pubkey_hex = key;
    if let Some(net) = v.get("net") {
        let server = net["server"].as_str().unwrap_or("").trim();
        let key = net["key"].as_str().unwrap_or("").trim();
        let ok_key = !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !server.starts_with("https://") || Url::parse(server).is_err() || !ok_key {
            return Err("the pairing code has a damaged company network part".to_string());
        }
        out.net_server = server.trim_end_matches('/').to_string();
        out.net_key = key.to_string();
    }
    Ok(())
}

fn parse_input(raw: &str, depth: usize, out: &mut Pairing) -> Result<(), String> {
    let s = clean(raw);
    if s.is_empty() {
        return Ok(());
    }
    if s.starts_with(CODE_PREFIX) {
        return parse_code(&s, out);
    }
    if is_token(&s) {
        out.token = s;
        return Ok(());
    }
    if is_hex64(&s) {
        out.hub_pubkey_hex = s.to_ascii_lowercase();
        return Ok(());
    }
    if s.contains("://") {
        return parse_url_input(&s, depth, out);
    }
    // host[:port] without a scheme
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        && s.contains(|c: char| c.is_ascii_digit() || c == '.')
    {
        let guess = format!("http://{s}");
        if let Ok(u) = Url::parse(&guess) {
            if u.host_str().is_some() {
                out.hub_url = origin_of(&u)?;
                return Ok(());
            }
        }
    }
    Err(format!(
        "'{}' is not a pairing code, hub address or token. Paste the pairing code from the console (starts with \"{CODE_PREFIX}\")",
        describe(&s)
    ))
}

/// Merges whatever was pasted into the three setup fields. Later fields only fill gaps.
pub fn resolve(inputs: &[&str]) -> Result<Pairing, String> {
    let mut merged = Pairing::default();
    for raw in inputs {
        let mut p = Pairing::default();
        parse_input(raw, 0, &mut p)?;
        if merged.hub_url.is_empty() {
            merged.hub_url = p.hub_url;
        }
        if merged.token.is_empty() {
            merged.token = p.token;
        }
        if merged.hub_pubkey_hex.is_empty() {
            merged.hub_pubkey_hex = p.hub_pubkey_hex;
        }
        if merged.net_key.is_empty() {
            (merged.net_server, merged.net_key) = (p.net_server, p.net_key);
        }
    }
    Ok(merged)
}

/// Checks that pairing has everything it needs. `already_enrolled` allows a bare re-install.
pub fn require_complete(p: &Pairing, already_enrolled: bool) -> Result<(), String> {
    match (p.hub_url.is_empty(), p.token.is_empty()) {
        (true, true) => Ok(()),
        (false, true) if already_enrolled => Ok(()),
        (false, true) => Err("a hub address was given but no pairing token. Paste the full pairing code from the console (it carries the address, token and key together)".to_string()),
        (true, false) => Err("a pairing token was given but no hub address. Paste the full pairing code from the console (it carries the address, token and key together)".to_string()),
        (false, false) => Ok(()),
    }
}

/// Credentials and pairing tokens must not travel to a remote cleartext hub.
pub fn require_secure_hub(hub: &str) -> Result<(), String> {
    if hub.is_empty() { return Ok(()); }
    let url = Url::parse(hub).map_err(|_| "the hub address is invalid".to_string())?;
    let loopback = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    if url.scheme() == "https" || (url.scheme() == "http" && loopback) {
        Ok(())
    } else {
        Err("the hub must use HTTPS for employee sign-in and pairing. Ask your administrator for a secure hub address".to_string())
    }
}

/// Decides what a reply from `GET {hub}/api/health` means for the installer.
pub fn judge_health_body(status: u16, content_type: &str, body: &str) -> Result<(), String> {
    if status != 200 {
        return Err(format!(
            "the address answered with HTTP {status}, not as an Ergon hub"
        ));
    }
    let v: Value = serde_json::from_str(body).map_err(|_| {
        if content_type.contains("html") || body.trim_start().starts_with('<') {
            "the address returned a web page, not an Ergon hub (is this a redirect or login page?)"
                .to_string()
        } else {
            "the address did not answer like an Ergon hub".to_string()
        }
    })?;
    if v["name"].as_str() != Some("ergon") {
        return Err("the address is a web service but not an Ergon hub".to_string());
    }
    if v["mode"].as_str() != Some("manager") {
        return Err("that Ergon is an employee workstation, not the management hub. Use the pairing code shown in the hub's management console".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "0f0e0d0c0b0a09080706050403020100ffeeddccbbaa99887766554433221100";

    fn sample() -> Pairing {
        Pairing {
            hub_url: "http://10.0.0.5:8473".into(),
            token: "ergd_abc123XYZ-_".into(),
            hub_pubkey_hex: KEY.into(),
            ..Default::default()
        }
    }

    #[test]
    fn code_carries_the_company_network_key() {
        let p = sample();
        let body = json!({"v": 1, "hub": "https://ergon.box.test", "token": p.token, "key": KEY, "net": {"server": "https://hs.box.test/", "key": "hskey-auth-Ab_9"}});
        let got = resolve(&[&format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(body.to_string()))]).unwrap();
        assert_eq!((got.net_server.as_str(), got.net_key.as_str()), ("https://hs.box.test", "hskey-auth-Ab_9"));
        for net in [json!({"server": "http://hs.box.test", "key": "k"}), json!({"server": "https://hs.box.test", "key": "a b"})] {
            let bad = json!({"v": 1, "hub": "https://ergon.box.test", "token": p.token, "key": KEY, "net": net});
            let e = resolve(&[&format!("{CODE_PREFIX}{}", URL_SAFE_NO_PAD.encode(bad.to_string()))]).unwrap_err();
            assert!(e.contains("company network"), "{e}");
        }
    }

    #[test]
    fn code_roundtrip_and_whitespace() {
        let code = encode_code(&sample());
        assert_eq!(resolve(&[&code]).unwrap(), sample());
        let wrapped = format!("  \"{}\n{}\"  ", &code[..20], &code[20..]);
        assert_eq!(resolve(&[&wrapped]).unwrap(), sample());
    }

    #[test]
    fn damaged_code_is_a_clear_error() {
        let code = encode_code(&sample());
        // However much was cut off, the person is told the one thing to do.
        for cut in [1, 2, 3, 9, code.len() / 2] {
            let e = resolve(&[&code[..code.len() - cut]]).unwrap_err();
            assert!(e.contains("damaged") && e.contains("Copy it again"), "cut {cut}: {e}");
        }
    }

    #[test]
    fn installer_link_unwraps_to_origin_and_token() {
        let p = resolve(&["http://10.0.0.5:8473/api/install/Ergon-Setup.exe?token=ergd_abc123XYZ-_&role=employee&port=8787"]).unwrap();
        assert_eq!(p.hub_url, "http://10.0.0.5:8473");
        assert_eq!(p.token, "ergd_abc123XYZ-_");
    }

    #[test]
    fn google_redirect_wrapper_is_unwrapped() {
        let inner = "http://10.0.0.5:8473/api/install/windows?token=ergd_abc123XYZ-_&port=8788";
        let enc: String = url::form_urlencoded::byte_serialize(inner.as_bytes()).collect();
        let wrapped =
            format!("https://www.google.com/url?q={enc}&sa=D&source=gmail&ust=1&usg=AOvVaw");
        let p = resolve(&[&wrapped]).unwrap();
        assert_eq!(p.hub_url, "http://10.0.0.5:8473");
        assert_eq!(p.token, "ergd_abc123XYZ-_");
    }

    #[test]
    fn gmail_page_is_rejected_with_advice() {
        let e = resolve(&["https://mail.google.com/mail/u/0/#inbox/FMfcgz"]).unwrap_err();
        assert!(e.contains("Google/Gmail"), "{e}");
        assert!(e.contains("ergonpair1."), "{e}");
    }

    #[test]
    fn non_hub_web_page_is_rejected() {
        assert!(resolve(&["https://example.com/some/article"]).is_err());
        assert!(resolve(&["file:///C:/x.txt"]).is_err());
        assert!(resolve(&["ftp://host/x"]).is_err());
        assert!(resolve(&["http://user:pw@10.0.0.5:8473"]).is_err());
    }

    #[test]
    fn bare_values_fill_gaps() {
        let p = resolve(&["10.0.0.5:8473", "ergd_abc123XYZ-_", KEY]).unwrap();
        assert_eq!(p, sample());
        let p = resolve(&["http://hub.local:8473/manage/"]).unwrap();
        assert_eq!(p.hub_url, "http://hub.local:8473");
        assert!(resolve(&["hello world"]).is_err());
    }

    #[test]
    fn completeness_rules() {
        let mut p = sample();
        assert!(require_complete(&p, false).is_ok());
        p.token.clear();
        assert!(require_complete(&p, false).is_err());
        assert!(require_complete(&p, true).is_ok());
        assert!(require_complete(&Pairing::default(), false).is_ok());
    }

    #[test]
    fn health_judgement() {
        assert!(judge_health_body(
            200,
            "application/json",
            r#"{"ok":true,"name":"ergon","mode":"manager"}"#
        )
        .is_ok());
        let e = judge_health_body(200, "text/html", "<html>sign in</html>").unwrap_err();
        assert!(e.contains("web page"), "{e}");
        assert!(judge_health_body(
            200,
            "application/json",
            r#"{"name":"ergon","mode":"employee"}"#
        )
        .unwrap_err()
        .contains("employee workstation"));
        assert!(judge_health_body(404, "", "").is_err());
    }
}
