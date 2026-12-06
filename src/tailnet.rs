//! The company's private network: Headscale (open source, the same apps as Tailscale) running on
//! the Ergon box. Ergon gives each person their own network account, puts a one-time join key in
//! every computer's pairing code, signs in a person's own phone, and takes every device of a
//! leaver off the network. It talks to Headscale's REST API with the key the box installer made.

use crate::auth::AuthUser;
use serde_json::{json, Value};
use std::time::Duration;

/// Headscale's API inside the box, its key, and the address devices sign in to.
fn config() -> Option<(String, String, String)> {
    let get = |k: &str| std::env::var(k).ok().map(|v| v.trim().trim_end_matches('/').to_string()).filter(|v| !v.is_empty());
    Some((get("ERGON_HEADSCALE_URL")?, get("ERGON_HEADSCALE_KEY")?, get("ERGON_HEADSCALE_PUBLIC_URL")?))
}

pub fn configured() -> bool {
    config().is_some()
}

/// The address devices sign in to (`https://hs.<company domain>`).
pub fn login_server() -> Option<String> {
    config().map(|(_, _, public)| public)
}

pub(crate) fn call(base: &str, key: &str, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(20)).build();
    let req = agent.request(method, &format!("{base}{path}")).set("Authorization", &format!("Bearer {key}"));
    let res = match body {
        Some(b) => req.send_json(b.clone()),
        None => req.call(),
    };
    match res {
        Ok(r) => Ok(r.into_json::<Value>().unwrap_or(Value::Null)),
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            Err(format!("the server answered {code}: {}", crate::truncate(text.trim(), 300)))
        }
        Err(ureq::Error::Transport(t)) => Err(format!("could not reach it: {}", t.kind())),
    }
}

fn hs(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let (base, key, _) = config().ok_or("the company network is not set up on this box")?;
    call(&base, &key, method, path, body).map_err(|e| format!("company network: {e}"))
}

/// The person's network account name: readable, and unique because it ends with part of their id.
pub fn net_user(user: &AuthUser) -> String {
    let mut name: String = user.username.to_ascii_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    name = name.trim_matches('-').chars().take(40).collect();
    let id: Vec<char> = user.id.chars().filter(char::is_ascii_alphanumeric).collect();
    let tail: String = id[id.len().saturating_sub(6)..].iter().collect();
    format!("{}-{tail}", if name.is_empty() { "user" } else { &name })
}

fn find_user(name: &str) -> Result<Option<Value>, String> {
    let v = hs("GET", &format!("/api/v1/user?name={name}"), None)?;
    Ok(v["users"].as_array().and_then(|u| u.iter().find(|u| u["name"] == name)).cloned())
}

/// The person's network account, created if needed, and in the admins group exactly when they are an Ergon admin
/// (admins' devices reach every port on the box; everyone else only its web pages).
fn ensure_user(user: &AuthUser) -> Result<Value, String> {
    let name = net_user(user);
    let account = match find_user(&name)? {
        Some(u) => u,
        None => hs("POST", "/api/v1/user", Some(&json!({"name": name, "displayName": user.display_name})))?["user"].clone(),
    };
    set_admin(&name, user.role.is_admin())?;
    Ok(account)
}

fn set_admin(name: &str, admin: bool) -> Result<(), String> {
    let raw = hs("GET", "/api/v1/policy", None)?["policy"].as_str().unwrap_or("").to_string();
    let mut policy: Value = if raw.trim().is_empty() { json!({}) } else {
        serde_json::from_str(&raw).map_err(|_| "company network: its access rules are not plain JSON, so Ergon cannot keep the admins group up to date".to_string())?
    };
    let member = json!(format!("{name}@"));
    let group = &mut policy["groups"]["group:admins"];
    let mut members = group.as_array().cloned().unwrap_or_default();
    if members.contains(&member) == admin {
        return Ok(());
    }
    if admin { members.push(member) } else { members.retain(|m| *m != member) }
    *group = Value::Array(members);
    let text = serde_json::to_string_pretty(&policy).map_err(|e| e.to_string())?;
    hs("PUT", "/api/v1/policy", Some(&json!({"policy": text}))).map(drop)
}

/// A one-time key that puts one computer on the network as this person's device. Valid for a day.
pub fn join_key(user: &AuthUser) -> Result<String, String> {
    let id = ensure_user(user)?["id"].clone();
    let expires = rfc3339(crate::records::now_millis() / 1000 + 86_400);
    let v = hs("POST", "/api/v1/preauthkey", Some(&json!({"user": id, "reusable": false, "ephemeral": false, "expiration": expires})))?;
    v["preAuthKey"]["key"].as_str().map(str::to_string).ok_or_else(|| "company network: no key came back".to_string())
}

/// Signs in a phone (or any device) that shows a Headscale sign-in link or code, as this person's.
pub fn add_device(user: &AuthUser, code: &str) -> Result<String, String> {
    // The phone shows `https://hs.../register/<id>` or a command ending in the id; take the id.
    let id = code.trim().trim_end_matches('/').rsplit(['/', ' ', '=']).next().unwrap_or("").trim();
    if id.len() < 8 || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("that is not the sign-in code the phone shows: copy the whole link from the phone's sign-in page".to_string());
    }
    let name = net_user(user);
    ensure_user(user)?;
    hs("POST", "/api/v1/auth/register", Some(&json!({"user": name, "authId": id})))?;
    Ok(format!("The device is now on the company network as {}'s", user.display_name))
}

/// Takes every device of this person off the network and deletes their network account.
pub fn remove_person(user: &AuthUser) -> Result<usize, String> {
    let name = net_user(user);
    let Some(account) = find_user(&name)? else { return Ok(0) };
    let nodes = hs("GET", &format!("/api/v1/node?user={name}"), None)?;
    let mut removed = 0;
    for n in nodes["nodes"].as_array().into_iter().flatten().filter(|n| n["user"]["name"] == name.as_str()) {
        hs("DELETE", &format!("/api/v1/node/{}", n["id"].as_str().unwrap_or_default()), None)?;
        removed += 1;
    }
    set_admin(&name, false)?;
    hs("DELETE", &format!("/api/v1/user/{}", account["id"].as_str().unwrap_or_default()), None)?;
    Ok(removed)
}

/// `YYYY-MM-DDTHH:MM:SSZ` for a Unix time (Howard Hinnant's days-to-civil).
fn rfc3339(secs: u64) -> String {
    let (days, rem) = ((secs / 86_400) as i64, secs % 86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_rfc3339_utc() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_796_574_000), "2026-12-06T16:20:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }
}
