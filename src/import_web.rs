//! Business apps as sources: any web API that returns JSON lists (with ready-made entries for
//! HubSpot and Airtable), and Google Sheets through the person's own Google sign-in. Read-only.

use crate::import::{Row, Table};
use crate::import_db::secret;
use crate::plugin_cloud;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;

/// (address, where the list is, where the next-page link is, next-page token (path, parameter))
fn preset(app: &str) -> Option<(&'static str, &'static str, &'static str, (&'static str, &'static str))> {
    let hub = |what: &'static str| Some((what, "results", "paging.next.link", ("", "")));
    match app {
        "hubspot-contacts" => hub("https://api.hubapi.com/crm/v3/objects/contacts?limit=100&properties=firstname,lastname,email,phone,company,jobtitle,lifecyclestage"),
        "hubspot-companies" => hub("https://api.hubapi.com/crm/v3/objects/companies?limit=100&properties=name,domain,phone,city,state,industry"),
        "hubspot-deals" => hub("https://api.hubapi.com/crm/v3/objects/deals?limit=100&properties=dealname,amount,dealstage,closedate,pipeline"),
        _ => None,
    }
}

pub(crate) fn at<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').filter(|p| !p.is_empty()).fold(v, |v, k| &v[k])
}

fn origin(url: &str) -> String {
    let p: Vec<&str> = url.splitn(4, '/').collect();
    format!("{}//{}", p[0], p.get(2).unwrap_or(&""))
}

/// `{"a": {"b": 1}}` becomes `a.b = 1`; lists stay as JSON text.
fn flat(prefix: &str, v: &Value, depth: usize, out: &mut Vec<(String, String)>) {
    match v {
        Value::Object(m) if depth < 3 => m.iter().for_each(|(k, x)| flat(&if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") }, x, depth + 1, out)),
        Value::Null => out.push((prefix.to_string(), String::new())),
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
        o => out.push((prefix.to_string(), o.to_string())),
    }
}

/// The settings a saved source runs with: a ready-made `app` fills in the rest.
fn settings(def: &Value) -> Result<(String, String, String, (String, String)), String> {
    let (url, rows, next, tok) = match def["app"].as_str().filter(|a| !a.is_empty() && *a != "other") {
        Some(a) => { let p = preset(a).ok_or_else(|| format!("unknown app '{a}'"))?; (p.0.to_string(), p.1.to_string(), p.2.to_string(), (p.3.0.to_string(), p.3.1.to_string())) }
        None => {
            let g = |k: &str| def[k].as_str().unwrap_or("").trim().to_string();
            (g("url"), g("rows_path"), g("next_path"), (g("next_token_path"), g("next_token_param")))
        }
    };
    if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") { return Err("the address must start with https://".into()); }
    Ok((url, rows, next, tok))
}

/// Where the list is and how to reach the next page.
struct Pager { rows: String, next: String, tok_path: String, tok_param: String, base: String }

impl Pager {
    fn items(&self, page: &Value) -> Vec<Vec<(String, String)>> {
        let list = if self.rows.is_empty() { page } else { at(page, &self.rows) };
        list.as_array().into_iter().flatten().map(|it| { let mut o = Vec::new(); flat("", it, 0, &mut o); o }).collect()
    }
    fn following(&self, page: &Value, cur: &str) -> Option<String> {
        if !self.next.is_empty() {
            let l = at(page, &self.next).as_str().filter(|l| !l.is_empty())?;
            // A link that points anywhere else would carry the token with it.
            return l.starts_with(&self.base).then(|| l.to_string());
        }
        let t = at(page, &self.tok_path).as_str().filter(|t| !self.tok_path.is_empty() && !t.is_empty())?;
        let (path, query) = cur.split_once('?').unwrap_or((cur, ""));
        let mut q: Vec<String> = query.split('&').filter(|p| !p.is_empty() && !p.starts_with(&format!("{}=", self.tok_param))).map(String::from).collect();
        q.push(format!("{}={}", self.tok_param, t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect::<String>()));
        Some(format!("{path}?{}", q.join("&")))
    }
}

/// Pages of one JSON list, followed by link or token. The first page is read now to learn the columns.
pub fn rest(root: &Path, def: &Value) -> Result<Table, String> {
    let (url, rows, next, (tok_path, tok_param)) = settings(def)?;
    let (bearer, data_dir) = (secret(root, def)?, root.to_path_buf());
    let get = move |u: &str| plugin_cloud::rest_get(&data_dir, u, &bearer);
    let pager = Pager { rows, next, tok_path, tok_param, base: origin(&url) };
    let first = get(&url)?;
    let mut buf: VecDeque<Vec<(String, String)>> = pager.items(&first).into();
    let columns: Vec<String> = buf.iter().fold(Vec::new(), |mut c, r| { r.iter().for_each(|(k, _)| if !c.contains(k) { c.push(k.clone()); }); c });
    if columns.is_empty() { return Err("the address answered, but no list of records was found in it (check where the list is)".into()); }
    let mut next = pager.following(&first, &url).map(|n| (n, ()));
    let cols = columns.clone();
    let rows = std::iter::from_fn(move || loop {
        if let Some(r) = buf.pop_front() {
            return Some(Ok(cols.iter().map(|c| r.iter().find(|(k, _)| k == c).map(|(_, v)| v.clone()).unwrap_or_default()).collect()) as Row);
        }
        let (u, _) = next.take()?;
        match get(&u) {
            Err(e) => return Some(Err(e)),
            Ok(page) => { next = pager.following(&page, &u).map(|n| (n, ())); buf = pager.items(&page).into(); }
        }
    });
    Ok(Table { columns, rows: Box::new(rows) })
}

fn sheet_id(s: &str) -> &str {
    s.split("/d/").nth(1).unwrap_or(s).split(['/', '?', '#']).next().unwrap_or(s)
}

/// One Google Sheet (first row is the header), read with the signed-in person's own Google account.
pub fn googlesheet(root: &Path, def: &Value) -> Result<Table, String> {
    let cfg = crate::import_mail::person_config(root, def["person"].as_str().ok_or("whose Google account?")?);
    let id = sheet_id(def["sheet"].as_str().ok_or("name the sheet")?.trim()).to_string();
    let not_connected = || "Google is not connected for that person. Sign in on the Connections page first".to_string();
    let range = match def["range"].as_str().map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) => r.to_string(),
        None => {
            let meta = plugin_cloud::google_get(&cfg, "https://sheets.googleapis.com", &format!("/v4/spreadsheets/{id}?fields=sheets.properties.title"))?.ok_or_else(not_connected)?;
            format!("'{}'", at(&meta, "sheets").get(0).and_then(|s| s["properties"]["title"].as_str()).ok_or("the sheet has no tabs")?.replace('\'', "''"))
        }
    };
    let enc: String = range.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.!:".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let v = plugin_cloud::google_get(&cfg, "https://sheets.googleapis.com", &format!("/v4/spreadsheets/{id}/values/{enc}?majorDimension=ROWS"))?.ok_or_else(not_connected)?;
    let mut rows = v["values"].as_array().into_iter().flatten().map(|r| r.as_array().into_iter().flatten().map(|c| c.as_str().map(String::from).unwrap_or_else(|| c.to_string())).collect::<Vec<String>>());
    let columns = rows.next().ok_or("the sheet is empty")?;
    Ok(Table { columns, rows: Box::new(rows.map(Ok).collect::<Vec<Row>>().into_iter()) })
}

/// Proves the source answers, without keeping what it said.
pub fn check(root: &Path, def: &Value) -> Result<(), String> {
    match def["kind"].as_str() { Some("googlesheet") => googlesheet(root, def), _ => rest(root, def) }.map(drop)
}
