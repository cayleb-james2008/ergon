//! "Let people sign in with our company accounts", asked in plain words by an administrator.
//!
//! The IT desk turns the ask into one checklist and one yes (see `it_desk`); this file holds what is specific
//! to sign-in: what each provider needs, the setup steps an administrator follows in the provider's own
//! pages, and the change itself. The work of signing in lives in `auth` (OpenID Connect with PKCE).

use crate::auth::{self, AuthStore, Role};
use crate::{secret_store, Config};
use serde_json::{json, Value};

/// Where the client secret waits between the ask and the yes. The decision itself never holds it.
const PENDING_SECRET: &str = "oidc:pending_secret";

/// One line of the checklist: its id, its words, and whether it waits on a person instead of Ergon.
pub type Line = (&'static str, String, bool);

pub struct Setup {
    pub summary: String,
    pub yes: String,
    pub lines: Vec<Line>,
}

/// (name people know it by, extra scopes, claim that carries roles). Microsoft and Okta only hand out the
/// refresh token that notices a leaver when asked with `offline_access`.
fn defaults(provider: &str) -> Option<(&'static str, &'static str, &'static str)> {
    Some(match provider {
        "microsoft" => ("Microsoft", "openid profile email offline_access", "roles"),
        "google" => ("Google", "openid profile email", "role"),
        "okta" => ("Okta", "openid profile email offline_access", "groups"),
        "keycloak" => ("Keycloak", "openid profile email", "groups"),
        "other" => ("your provider", "openid profile email", "groups"),
        _ => return None,
    })
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").trim().to_string()
}

/// The address a provider must list as Ergon's return address, as far as this box knows it.
pub fn return_address() -> String {
    std::env::var("ERGON_PUBLIC_URL")
        .or_else(|_| std::env::var("SERVICE_URL_ERGON"))
        .ok()
        .and_then(|u| crate::parse_public_url(&u))
        .map_or_else(|| "<the address you open Ergon at>/api/auth/oidc/callback".to_string(), |(origin, _, _)| format!("{origin}/api/auth/oidc/callback"))
}

/// Turns what the agent asked for into exact settings, or says what is missing.
pub fn canonical(requester: &str, input: &Value) -> Result<Value, String> {
    let provider = text(input, "provider").to_ascii_lowercase();
    if provider == "off" {
        return Ok(json!({"kind": "sign_in", "provider": "off", "requested_by": requester}));
    }
    let (_, scopes, role_claim) = defaults(&provider).ok_or("provider must be microsoft, google, okta, keycloak, other, or off")?;
    let issuer = match provider.as_str() {
        "microsoft" => match text(input, "tenant") {
            t if t.is_empty() || t.contains(['/', ' ']) => return Err("Microsoft needs the Directory (tenant) ID, or the company's domain name, from the app's Overview page".to_string()),
            t => format!("https://login.microsoftonline.com/{t}/v2.0"),
        },
        "google" => "https://accounts.google.com".to_string(),
        _ => text(input, "issuer").trim_end_matches('/').to_string(),
    };
    if !issuer.starts_with("http") {
        return Err("the provider's address is missing: for Keycloak it looks like https://host/realms/name, for Okta https://company.okta.com".to_string());
    }
    let client_id = text(input, "client_id");
    if client_id.is_empty() {
        return Err("the application (client) ID is missing: it is on the provider's page for the Ergon app".to_string());
    }
    let roles: serde_json::Map<String, Value> = match &input["roles"] {
        Value::Null => Default::default(),
        v => auth::parse_role_map(v)?.into_iter().map(|(k, r)| (k, json!(r.as_str()))).collect(),
    };
    let claim = Some(text(input, "role_claim")).filter(|c| !c.is_empty()).unwrap_or_else(|| role_claim.to_string());
    let create_accounts = input["create_accounts"].as_bool().unwrap_or(false);
    let domains: Vec<String> = match &input["domains"] {
        Value::Array(a) => a.iter().filter_map(|d| d.as_str()).map(String::from).collect(),
        Value::String(s) => s.split(',').map(String::from).collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .map(|d| d.trim().trim_start_matches('@').to_ascii_lowercase())
    .filter(|d| !d.is_empty())
    .collect();
    if create_accounts && domains.is_empty() {
        return Err("to make accounts on first sign-in, say which email domain may (for example acme.com)".to_string());
    }
    Ok(json!({
        "kind": "sign_in", "provider": provider, "issuer": issuer, "client_id": client_id, "scopes": scopes,
        "role_claim": claim, "roles": roles, "create_accounts": create_accounts, "domains": domains,
        "has_secret": !text(input, "client_secret").is_empty(), "requested_by": requester,
    }))
}

/// Keeps the secret apart from the decision until the yes (or forgets it when there is none).
pub fn keep_secret(root: &Config, input: &Value) -> Result<(), String> {
    match input["client_secret"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => secret_store::set_secret(&root.data_dir, PENDING_SECRET, s),
        None => secret_store::delete_secret(&root.data_dir, PENDING_SECRET).map(|_| ()),
    }
}

pub fn plan(auth: &AuthStore, p: &Value) -> Result<Setup, String> {
    if text(p, "provider") == "off" {
        let lines = vec![
            ("turn_on", "Turn off the company sign-in button".to_string(), false),
            ("passwords", "People who only ever signed in with their company account have no Ergon password: set one under People, or send them a new sign-in link".to_string(), true),
        ];
        return Ok(Setup { summary: "Turn off company sign-in".to_string(), yes: "Turn it off".to_string(), lines });
    }
    let issuer = text(p, "issuer");
    let provider = text(p, "provider");
    let name = defaults(&provider).map_or("your provider", |d| d.0);
    auth::check_oidc_provider(&issuer).map_err(|e| format!("{name} {e}. Check the tenant or address you gave me"))?;
    let roles = p["roles"].as_object().cloned().unwrap_or_default();
    let who = if roles.is_empty() {
        format!("Everyone is a team member unless {name} sends a role named admin, pm, ae, office, installer or member; you can change a person's role in Ergon")
    } else {
        let list: Vec<String> = roles.iter().map(|(g, r)| format!("{g} is {}", crate::it_desk::role_label(Role::parse_lenient(r.as_str().unwrap_or(""))).to_lowercase())).collect();
        format!("Roles come from {name} and follow it at every sign-in: {}; everyone else is a team member", list.join(", "))
    };
    let no_email = auth.list_users().iter().filter(|u| u.email.is_none() && !u.disabled).count();
    let accounts = if p["create_accounts"] == true {
        let d: Vec<String> = p["domains"].as_array().into_iter().flatten().filter_map(|d| d.as_str()).map(|d| format!("@{d}")).collect();
        format!("Anyone with an email at {} gets an account the first time they sign in", d.join(" or "))
    } else if no_email > 0 {
        format!("Only people who already have an Ergon account can sign in, matched by their company email ({no_email} account{} still {} no email: add it under People first)", if no_email == 1 { "" } else { "s" }, if no_email == 1 { "has" } else { "have" })
    } else {
        "Only people who already have an Ergon account can sign in, matched by their company email".to_string()
    };
    let lines = vec![
        ("check", format!("{name} answers at {issuer}"), false),
        ("turn_on", format!("Turn on \"Sign in with your company account\" with {name}"), false),
        ("roles", who, false),
        ("accounts", accounts, false),
        ("passwords", format!("Once someone signs in this way their Ergon password stops working. To remove a person, turn them off at {name}: Ergon notices within 5 minutes and signs them out"), false),
        ("return_address", format!("{name} must list this as Ergon's return address: {}", return_address()), true),
        ("test", "You sign in once with the new button to check it works".to_string(), true),
    ];
    Ok(Setup { summary: format!("Let people sign in with their {name} accounts"), yes: "Turn it on".to_string(), lines })
}

/// Makes the change. The secret comes out of the vault slot it waited in.
pub fn apply(auth: &AuthStore, root: &Config, p: &Value) -> Result<String, String> {
    if text(p, "provider") == "off" {
        auth.update_oidc_config(&json!({"enabled": false})).map_err(|(_, e)| e)?;
        return Ok("Turned off company sign-in".to_string());
    }
    let mut body = json!({
        "enabled": true, "issuer": p["issuer"], "client_id": p["client_id"], "scopes": p["scopes"], "role_claim": p["role_claim"],
        "role_map": p["roles"], "auto_provision": p["create_accounts"], "allowed_email_domains": p["domains"],
        "default_role": "member", "redirect_uri": "",
    });
    if p["has_secret"] == true {
        body["client_secret"] = json!(secret_store::get_secret(&root.data_dir, PENDING_SECRET)?.ok_or("the secret was not kept: ask again and paste it again")?);
    } else {
        body["clear_client_secret"] = json!(true);
    }
    auth.update_oidc_config(&body).map_err(|(_, e)| e)?;
    let _ = secret_store::delete_secret(&root.data_dir, PENDING_SECRET);
    Ok(format!("Turned on company sign-in with {}", text(p, "issuer")))
}

/// What the administrator does in the provider's own pages, in order, ending with what to send back.
pub fn guide(provider: &str) -> Result<String, String> {
    let uri = return_address();
    let steps = match provider {
        "microsoft" => format!("Microsoft (about 5 minutes, at https://entra.microsoft.com):\n\
1. Identity, Applications, App registrations, New registration. Name it Ergon. Supported account types: this organizational directory only.\n\
2. Under Redirect URI pick Web and paste {uri}. Press Register.\n\
3. On the app's Overview page copy two values: Application (client) ID and Directory (tenant) ID.\n\
4. Certificates & secrets, New client secret. Copy the secret's Value now (it is shown once).\n\
5. Optional, for roles: App roles, create roles whose Value is admin, pm, ae, office, installer or member, then Enterprise applications, Ergon, Users and groups, and give your groups those roles.\n\
Your company's own MFA and conditional access rules apply when people sign in. Send me the tenant ID, the client ID and the secret."),
        "google" => format!("Google (about 5 minutes, at https://console.cloud.google.com):\n\
1. APIs & Services, OAuth consent screen: choose Internal so only your company's accounts can sign in.\n\
2. Credentials, Create credentials, OAuth client ID, type Web application. Under Authorized redirect URIs paste {uri}.\n\
3. Copy the Client ID and Client secret.\n\
Google does not send roles, so everyone is a team member and you change roles in Ergon. Send me the client ID and secret, and your email domain if new people should get accounts on first sign-in."),
        "okta" => format!("Okta (about 5 minutes, in your Okta admin page):\n\
1. Applications, Create App Integration, OIDC, Web Application. Sign-in redirect URI: {uri}. Under Assignments choose who may use it.\n\
2. Allow the Refresh Token grant, so Ergon can notice when someone is turned off.\n\
3. Copy the Client ID and Client secret, and your Okta address (https://company.okta.com).\n\
4. Optional, for roles: add a groups claim to the app's ID token, and tell me which group means which role.\n\
Send me the address, client ID and secret."),
        "keycloak" => format!("Keycloak (about 5 minutes, in the admin console):\n\
1. Clients, Create client: OpenID Connect, client ID ergon, Client authentication on. Valid redirect URI: {uri}. Leave Standard flow on.\n\
2. Credentials tab: copy the Client secret.\n\
3. Optional, for roles: Client scopes, add a Group Membership mapper named groups (Full group path off, add to ID token and userinfo), and tell me which group means which role.\n\
4. Turn on two-step sign-in for your realm in Authentication if you want MFA.\n\
Send me the realm address (https://host/realms/name), client ID and secret."),
        "other" => format!("Any OpenID Connect provider: create a web application for Ergon, set its redirect (return) address to {uri}, and allow the authorization code flow. Send me the provider's address (the one that ends before /.well-known/openid-configuration), the client ID and the client secret. If it can send a groups claim, tell me which group means which role."),
        _ => return Err("provider must be microsoft, google, okta, keycloak or other".to_string()),
    };
    Ok(steps)
}
