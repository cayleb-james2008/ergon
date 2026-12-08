//! Company sign-in (OpenID Connect) against a stand-in identity server: roles follow the provider's groups,
//! an unconfirmed email never gets in, a leaver is signed out when the provider refuses them, passwords stop
//! working for company accounts, the client secret stays out of the config file, and an administrator sets it
//! all up by asking the agent. The same checks run against a real Keycloak in scripts/sso-proof/.

use ergon_rs::tools::{execute_tool_full, ToolCtx};
use ergon_rs::{secret_store, Config, Person};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once};

const SECRET: &str = "chat-secret-9";

struct Resp {
    status: u16,
    location: String,
    cookie: String,
    body: Value,
}

fn http(port: u16, method: &str, path: &str, body: Option<&Value>, cookie: &str) -> Resp {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let body = body.map(|b| b.to_string());
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    if let Some(b) = &body {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    if !cookie.is_empty() {
        req.push_str(&format!("Cookie: {cookie}\r\n"));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    if let Some(b) = &body {
        s.write_all(b.as_bytes()).unwrap();
    }
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let header = |name: &str| {
        head.lines()
            .filter(|l| l.to_ascii_lowercase().starts_with(name))
            .filter_map(|l| l.split_once(':').map(|(_, v)| v.trim().to_string()))
            .collect::<Vec<_>>()
    };
    let cookie = header("set-cookie").into_iter().filter_map(|c| c.split(';').next().map(String::from)).find(|c| c.starts_with("ergon_session=")).unwrap_or_default();
    Resp { status, location: header("location").pop().unwrap_or_default(), cookie, body: serde_json::from_str(rest).unwrap_or(Value::Null) }
}

// ---------------------------------------------------------------------------
// A stand-in identity server: discovery, authorization-code and refresh-token grants with PKCE.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct IdpState {
    claims: HashMap<String, Value>,
    codes: HashMap<String, (String, String, String)>,
    refresh: HashMap<String, String>,
    off: HashSet<String>,
    down: bool,
    no_refresh: bool,
    n: u64,
}

struct Idp {
    issuer: String,
    st: Arc<Mutex<IdpState>>,
}

impl Idp {
    fn start() -> Idp {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let issuer = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let st: Arc<Mutex<IdpState>> = Arc::default();
        let (st2, iss) = (st.clone(), issuer.clone());
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let (st, iss) = (st2.clone(), iss.clone());
                std::thread::spawn(move || serve_idp(s, &st, &iss));
            }
        });
        Idp { issuer, st }
    }

    fn person(&self, sub: &str, claims: Value) {
        self.st.lock().unwrap().claims.insert(sub.to_string(), claims);
    }

    /// What the provider's own page does after someone signs in there: hands back a code.
    fn code_for(&self, sub: &str, auth_url: &str) -> String {
        let q = |k: &str| auth_url.split(&format!("{k}=")).nth(1).and_then(|v| v.split('&').next()).unwrap_or("").to_string();
        let mut st = self.st.lock().unwrap();
        st.n += 1;
        let code = format!("code-{}", st.n);
        st.codes.insert(code.clone(), (sub.to_string(), q("nonce"), q("code_challenge")));
        code
    }
}

fn serve_idp(mut s: TcpStream, st: &Mutex<IdpState>, issuer: &str) {
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buf = [0u8; 4096];
    let (mut head_end, mut want) = (None, 0usize);
    while let Ok(n) = s.read(&mut buf) {
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
        if head_end.is_none() {
            if let Some(p) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                head_end = Some(p + 4);
                let head = String::from_utf8_lossy(&raw[..p]).to_ascii_lowercase();
                want = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse().ok()).unwrap_or(0);
            }
        }
        if head_end.is_some_and(|h| raw.len() >= h + want) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&raw).to_string();
    let first = text.lines().next().unwrap_or("");
    let path = first.split_whitespace().nth(1).unwrap_or("");
    let body = text.split_once("\r\n\r\n").map_or("", |(_, b)| b);
    let reply = |s: &mut TcpStream, status: u16, v: Value| {
        let b = v.to_string();
        let _ = s.write_all(format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).as_bytes());
    };
    if path == "/.well-known/openid-configuration" {
        return reply(&mut s, 200, json!({"issuer": issuer, "authorization_endpoint": format!("{issuer}/authorize"), "token_endpoint": format!("{issuer}/token")}));
    }
    let form: HashMap<String, String> = body.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.to_string())).collect();
    let mut st = st.lock().unwrap();
    if st.down {
        return reply(&mut s, 503, json!({"error": "temporarily_unavailable"}));
    }
    if form.get("client_secret").map(String::as_str) != Some(SECRET) {
        return reply(&mut s, 401, json!({"error": "invalid_client"}));
    }
    st.n += 1;
    let fresh = format!("refresh-{}", st.n);
    let token = |st: &mut IdpState, sub: &str, nonce: &str| {
        let mut claims = st.claims[sub].clone();
        claims["iss"] = json!(issuer);
        claims["aud"] = json!("ergon-test-client");
        claims["exp"] = json!(ergon_rs::records::now_millis() / 1000 + 3600);
        claims["sub"] = json!(sub);
        claims["nonce"] = json!(nonce);
        let id_token = format!("{}.{}.sig", ergon_rs::auth::base64url_encode_nopad(br#"{"alg":"none"}"#), ergon_rs::auth::base64url_encode_nopad(claims.to_string().as_bytes()));
        let mut out = json!({"access_token": "at", "token_type": "Bearer", "id_token": id_token});
        if !st.no_refresh {
            st.refresh.insert(fresh.clone(), sub.to_string());
            out["refresh_token"] = json!(fresh);
        }
        out
    };
    match form.get("grant_type").map(String::as_str) {
        Some("authorization_code") => {
            let Some((sub, nonce, challenge)) = st.codes.remove(form.get("code").map_or("", String::as_str)) else {
                return reply(&mut s, 400, json!({"error": "invalid_grant"}));
            };
            let verifier = form.get("code_verifier").map_or("", String::as_str);
            if ergon_rs::auth::base64url_encode_nopad(&ergon_rs::tripwire::sha256(verifier.as_bytes())) != challenge {
                return reply(&mut s, 400, json!({"error": "invalid_grant", "error_description": "PKCE"}));
            }
            let out = token(&mut st, &sub, &nonce);
            reply(&mut s, 200, out)
        }
        Some("refresh_token") => {
            let old = form.get("refresh_token").map_or("", String::as_str);
            match st.refresh.remove(old) {
                Some(sub) if !st.off.contains(&sub) => {
                    let out = token(&mut st, &sub, "");
                    reply(&mut s, 200, out)
                }
                _ => reply(&mut s, 400, json!({"error": "invalid_grant", "error_description": "Account disabled"})),
            }
        }
        _ => reply(&mut s, 400, json!({"error": "unsupported_grant_type"})),
    }
}

// ---------------------------------------------------------------------------
// A real Ergon server with a first administrator.
// ---------------------------------------------------------------------------

struct World {
    port: u16,
    cfg: Config,
    admin: Person,
    cookie: String,
    idp: Idp,
}

impl World {
    fn new(tag: &str) -> World {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| std::env::set_var("ERGON_SSO_RECHECK_SECS", "1"));
        let root: PathBuf = std::env::temp_dir().join(format!("ergon-sso-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = Config {
            data_dir: root.join("data"),
            workspace_dir: root.join("data/workspace"),
            memory_path: root.join("data/memory.md"),
            model_base_url: "http://127.0.0.1:9/v1".into(),
            model_id: "offline".into(),
            api_key: None,
        };
        cfg.ensure_dirs().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let c = cfg.clone();
        std::thread::spawn(move || {
            let _ = ergon_rs::serve_with_gate(l, c, None);
        });
        std::thread::sleep(std::time::Duration::from_millis(80));
        let r = http(port, "POST", "/api/auth/setup", Some(&json!({"username": "ada", "password": "AdminPassword123", "display_name": "Ada Admin", "email": "ada@acme.test"})), "");
        assert_eq!(r.status, 201, "{}", r.body);
        let admin = Person { id: r.body["user"]["person_id"].as_str().unwrap().into(), name: "Ada Admin".into(), role: "admin".into() };
        World { port, cfg, admin, cookie: r.cookie, idp: Idp::start() }
    }

    fn configure(&self, extra: Value) -> Resp {
        let mut body = json!({"enabled": true, "issuer": self.idp.issuer, "client_id": "ergon-test-client", "client_secret": SECRET, "auto_provision": true, "allowed_email_domains": ["acme.test"]});
        for (k, v) in extra.as_object().unwrap() {
            body[k] = v.clone();
        }
        let r = http(self.port, "PUT", "/api/auth/oidc/config", Some(&body), &self.cookie);
        assert_eq!(r.status, 200, "{}", r.body);
        r
    }

    /// Someone signs in through the company's provider. Returns the callback's answer.
    fn sign_in(&self, sub: &str, json_mode: bool) -> Resp {
        let start = http(self.port, "GET", "/api/auth/oidc/login?json=1", None, "");
        assert_eq!(start.status, 200, "{}", start.body);
        let url = start.body["authorization_url"].as_str().unwrap().to_string();
        let state = url.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let code = self.idp.code_for(sub, &url);
        // The state cookie the login set stands for the same browser coming back.
        let bind = format!("ergon_oidc={}", ergon_rs::tripwire::sha256_hex(state.as_bytes()));
        http(self.port, "GET", &format!("/api/auth/oidc/callback?code={code}&state={state}{}", if json_mode { "&json=1" } else { "" }), None, &bind)
    }

    fn me(&self, cookie: &str) -> Value {
        http(self.port, "GET", "/api/auth/me", None, cookie).body
    }

    fn role_of(&self, cookie: &str) -> String {
        self.me(cookie)["user"]["role"].as_str().unwrap_or("none").to_string()
    }

    fn ask(&self, person: &Person, args: Value) -> Result<String, String> {
        let lib = Arc::new(Mutex::new(ergon_rs::library::Library::load(&self.cfg.data_dir)));
        let ctx = ToolCtx { library: lib, root_data_dir: self.cfg.data_dir.clone(), person_id: person.id.clone() };
        execute_tool_full(&self.cfg.person_config(person), &ctx, "request_it_change", &args)
    }
}

fn person_claims(email: &str, extra: Value) -> Value {
    let mut c = json!({"email": email, "email_verified": true, "name": email.split('@').next().unwrap()});
    for (k, v) in extra.as_object().unwrap() {
        c[k] = v.clone();
    }
    c
}

#[test]
fn the_providers_groups_decide_roles_at_every_sign_in() {
    let w = World::new("roles");
    w.configure(json!({"role_claim": "groups", "role_map": {"ergon-admins": "admin", "Ergon-Office": "office"}}));
    w.idp.person("o", person_claims("olive@acme.test", json!({"groups": ["ergon-office"]})));
    w.idp.person("b", person_claims("bea@acme.test", json!({"groups": ["ergon-office", "ergon-admins"]})));
    w.idp.person("n", person_claims("ned@acme.test", json!({})));

    let o = w.sign_in("o", true);
    assert_eq!(o.status, 200, "{}", o.body);
    assert_eq!(w.role_of(&o.cookie), "office");
    assert_eq!(w.role_of(&w.sign_in("b", true).cookie), "admin", "the highest of several groups wins");
    assert_eq!(w.role_of(&w.sign_in("n", true).cookie), "member", "in none of the mapped groups is the default role");

    // Moved to another group at the provider: the next sign-in follows.
    w.idp.person("o", person_claims("olive@acme.test", json!({"groups": ["ergon-admins"]})));
    assert_eq!(w.role_of(&w.sign_in("o", true).cookie), "admin");

    // A nested claim, the way Keycloak sends realm roles.
    w.configure(json!({"role_claim": "realm_access.roles", "role_map": {"office": "office"}}));
    w.idp.person("o", person_claims("olive@acme.test", json!({"realm_access": {"roles": ["office"]}})));
    assert_eq!(w.role_of(&w.sign_in("o", true).cookie), "office");

    // Without a map, a claim that names an Ergon role is used as it is.
    w.configure(json!({"role_claim": "role", "role_map": {}}));
    w.idp.person("o", person_claims("olive@acme.test", json!({"role": "installer"})));
    assert_eq!(w.role_of(&w.sign_in("o", true).cookie), "installer");
    // A map that names no real role is refused.
    let bad = http(w.port, "PUT", "/api/auth/oidc/config", Some(&json!({"role_map": {"x": "king"}})), &w.cookie);
    assert_eq!(bad.status, 400, "{}", bad.body);
}

#[test]
fn the_last_administrator_is_never_demoted_by_the_provider() {
    let w = World::new("last-admin");
    w.configure(json!({"role_claim": "groups", "role_map": {"ergon-admins": "admin"}}));
    // Ada is the only administrator and the provider says nothing about her groups.
    w.idp.person("ada-sub", person_claims("ada@acme.test", json!({})));
    let r = w.sign_in("ada-sub", true);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(w.role_of(&r.cookie), "admin");
}

#[test]
fn an_unconfirmed_email_never_signs_in_or_takes_over_an_account() {
    let w = World::new("unverified");
    w.configure(json!({}));
    w.idp.person("u", person_claims("ada@acme.test", json!({"email_verified": false})));
    let r = w.sign_in("u", true);
    assert_eq!(r.status, 403, "{}", r.body);
    assert!(r.body["error"].as_str().unwrap().contains("not confirmed"));
    // A person in a browser is sent back to the sign-in page with that sentence, not shown JSON.
    let r = w.sign_in("u", false);
    assert_eq!(r.status, 302);
    assert!(r.location.starts_with("/#sso_error=") && r.location.contains("not%20confirmed"), "{}", r.location);
    // A provider that says nothing about it counts as unconfirmed: Ada's own account is not handed over.
    w.idp.person("v", json!({"email": "ada@acme.test", "name": "Not Ada"}));
    let r = w.sign_in("v", true);
    assert_eq!(r.status, 403, "{}", r.body);
    assert!(r.cookie.is_empty());
}

#[test]
fn a_leaver_is_signed_out_when_the_provider_refuses_them_and_an_outage_signs_nobody_out() {
    let w = World::new("leaver");
    w.configure(json!({}));
    w.idp.person("leo", person_claims("leo@acme.test", json!({})));
    w.idp.person("sam", person_claims("sam@acme.test", json!({})));
    let (leo, sam) = (w.sign_in("leo", true).cookie, w.sign_in("sam", true).cookie);
    assert_eq!(w.me(&leo)["authenticated"], true);

    // The provider is down: nobody loses anything.
    w.idp.st.lock().unwrap().down = true;
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(w.me(&leo)["authenticated"], true);
    w.idp.st.lock().unwrap().down = false;

    // The company turns Leo off at the provider. Within moments Ergon signs Leo out; Sam stays.
    w.idp.st.lock().unwrap().off.insert("leo".into());
    let started = std::time::Instant::now();
    while w.me(&leo)["authenticated"] == true && started.elapsed().as_secs() < 20 {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    assert_eq!(w.me(&leo)["authenticated"], false, "Leo is still signed in");
    assert_eq!(w.me(&sam)["authenticated"], true, "Sam was signed out too");
    // And the provider will not sign Leo in again.
    w.idp.st.lock().unwrap().claims.remove("leo");
    assert_ne!(w.sign_in("leo", true).status, 200);
}

#[test]
fn company_accounts_have_no_password_route_and_a_provider_without_refresh_gets_a_short_session() {
    let w = World::new("passwords");
    w.configure(json!({}));
    let made = http(w.port, "POST", "/api/auth/users", Some(&json!({"username": "pia", "password": "Passw0rd-long-1", "role": "member", "email": "pia@acme.test"})), &w.cookie);
    assert_eq!(made.status, 201, "{}", made.body);
    let login = |pw: &str| http(w.port, "POST", "/api/auth/login", Some(&json!({"username": "pia", "password": pw})), "").status;
    assert_eq!(login("Passw0rd-long-1"), 200);

    w.idp.st.lock().unwrap().no_refresh = true;
    w.idp.person("pia-sub", person_claims("pia@acme.test", json!({})));
    let r = w.sign_in("pia-sub", true);
    assert_eq!(r.status, 200, "{}", r.body);
    let left = r.body["expires_at_ms"].as_u64().unwrap().saturating_sub(ergon_rs::records::now_millis());
    assert!(left <= 3_600_000, "no refresh token: the session must be short, not {left} ms");

    assert_eq!(login("Passw0rd-long-1"), 401, "a company account has no password route");
    w.configure(json!({"enabled": false}));
    assert_eq!(login("Passw0rd-long-1"), 200, "turning company sign-in off gives passwords back");
}

#[test]
fn the_client_secret_is_kept_in_the_vault_and_never_in_the_config_file() {
    let w = World::new("secret");
    w.configure(json!({}));
    let file = std::fs::read_to_string(w.cfg.data_dir.join("oidc_config.json")).unwrap();
    assert!(!file.contains(SECRET) && file.contains("vault:oidc:client_secret"), "{file}");
    assert_eq!(secret_store::get_secret(&w.cfg.data_dir, "oidc:client_secret").unwrap().as_deref(), Some(SECRET));
    assert_eq!(ergon_rs::auth::AuthStore::load(&w.cfg.data_dir).oidc_config_public()["has_client_secret"], true);
    // The provider only answers when it is given that secret, so signing in proves it was read back.
    w.idp.person("p", person_claims("pat@acme.test", json!({})));
    assert_eq!(w.sign_in("p", true).status, 200);
    let shown = http(w.port, "GET", "/api/auth/oidc/config", None, &w.cookie).body.to_string();
    assert!(!shown.contains(SECRET));
}

#[test]
fn an_administrator_sets_up_company_sign_in_by_asking_and_one_yes() {
    let w = World::new("chat");
    let ask = |args: Value| w.ask(&w.admin, args);
    // Only administrators.
    let sam = http(w.port, "POST", "/api/auth/users", Some(&json!({"username": "sam", "password": "Passw0rd-long-1", "role": "member", "display_name": "Sam", "email": "sam@acme.test"})), &w.cookie);
    let sam = Person { id: sam.body["user"]["person_id"].as_str().unwrap().into(), name: "Sam".into(), role: "member".into() };
    assert!(w.ask(&sam, json!({"kind": "sign_in_guide", "provider": "keycloak"})).unwrap_err().contains("only an administrator"));

    // The guide says what to click and which values to send back.
    let guide = ask(json!({"kind": "sign_in_guide", "provider": "microsoft"})).unwrap();
    assert!(guide.contains("Directory (tenant) ID") && guide.contains("/api/auth/oidc/callback") && guide.contains("Company sign-in is off now"), "{guide}");
    assert!(ask(json!({"kind": "sign_in_guide", "provider": "nope"})).is_err());

    // A provider that does not answer is refused in plain words; asking changes nothing.
    let why = ask(json!({"kind": "sign_in", "provider": "other", "issuer": "http://127.0.0.1:9", "client_id": "c"})).unwrap_err();
    assert!(why.contains("did not answer"), "{why}");
    assert!(ask(json!({"kind": "sign_in", "provider": "microsoft", "client_id": "c"})).unwrap_err().contains("tenant"));
    assert!(ask(json!({"kind": "sign_in", "provider": "other", "issuer": w.idp.issuer, "client_id": "c", "create_accounts": true})).unwrap_err().contains("email domain"));

    let card = ask(json!({"kind": "sign_in", "provider": "other", "issuer": w.idp.issuer, "client_id": "ergon-test-client", "client_secret": SECRET, "roles": {"ergon-admins": "admin"}, "create_accounts": true, "domains": ["acme.test"]})).unwrap();
    assert!(card.contains("waiting for your approval") && card.contains("Nothing has changed yet"), "{card}");
    assert!(card.contains("ergon-admins is ai & it lead") && card.contains("@acme.test") && card.contains("return address"), "{card}");
    assert!(!card.contains(SECRET));
    assert_eq!(http(w.port, "GET", "/api/auth/oidc/config", None, &w.cookie).body["enabled"], false);
    // The decision on disk never holds the secret.
    let decisions = http(w.port, "GET", "/api/decisions", None, &w.cookie).body.to_string();
    assert!(!decisions.contains(SECRET));
    let id = http(w.port, "GET", "/api/decisions", None, &w.cookie).body["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap()["id"].as_str().unwrap().to_string();

    // Saying no changes nothing and forgets the secret.
    let no = http(w.port, "POST", &format!("/api/decisions/{id}/deny"), None, &w.cookie);
    assert_eq!(no.status, 200);
    assert!(secret_store::get_secret(&w.cfg.data_dir, "oidc:pending_secret").unwrap().is_none());
    assert_eq!(http(w.port, "GET", "/api/auth/oidc/config", None, &w.cookie).body["enabled"], false);

    // Ask again, say yes: it is on, roles are mapped, and the next person signs in as an administrator.
    ask(json!({"kind": "sign_in", "provider": "other", "issuer": w.idp.issuer, "client_id": "ergon-test-client", "client_secret": SECRET, "roles": {"ergon-admins": "admin"}, "create_accounts": true, "domains": ["acme.test"]})).unwrap();
    let id = http(w.port, "GET", "/api/decisions", None, &w.cookie).body["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap()["id"].as_str().unwrap().to_string();
    let yes = http(w.port, "POST", &format!("/api/decisions/{id}/approve"), None, &w.cookie);
    assert_eq!(yes.status, 200, "{}", yes.body);
    assert!(yes.body.to_string().contains("Done."), "{}", yes.body);
    let cfg = http(w.port, "GET", "/api/auth/oidc/config", None, &w.cookie).body;
    assert!(cfg["configured"] == true && cfg["has_client_secret"] == true && cfg["role_map"]["ergon-admins"] == "admin" && cfg["auto_provision"] == true, "{cfg}");
    assert_eq!(http(w.port, "GET", "/api/health", None, "").body["oidc_enabled"], true);
    w.idp.person("boss", person_claims("boss@acme.test", json!({"groups": ["ergon-admins"]})));
    let r = w.sign_in("boss", true);
    assert_eq!(r.status, 200, "{}", r.body);
    assert_eq!(w.role_of(&r.cookie), "admin");

    // And it can be turned off the same way.
    ask(json!({"kind": "sign_in", "provider": "off"})).unwrap();
    let id = http(w.port, "GET", "/api/decisions", None, &w.cookie).body["decisions"].as_array().unwrap().iter().find(|d| d["kind"] == "it_change" && d["status"] == "pending").unwrap()["id"].as_str().unwrap().to_string();
    assert_eq!(http(w.port, "POST", &format!("/api/decisions/{id}/approve"), None, &w.cookie).status, 200);
    assert_eq!(http(w.port, "GET", "/api/health", None, "").body["oidc_enabled"], false);
}
