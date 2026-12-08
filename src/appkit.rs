//! Company apps: one house style, who is using them, a table store per app, and the build step agents use.
//!
//! An app is a single html page under `<root>/company/apps/<slug>/`. It links the shared
//! `house.css` and `kit.js` (so every app looks like Ergon and a company can restyle all of them
//! in one place). The page runs in a locked frame with no network of its own: everything it keeps
//! or asks goes through the kit to Ergon, which adds who is asking. Records live in tables
//! (`tables/<name>.json`, one row each with who added it); the app's scope says who may open it and
//! whether people see each other's rows. A new or changed page waits for the person's "Would this
//! help?" yes before it goes live in the company library.

use crate::auth::Role;
use crate::library::{load_suite, save_suite, with_suite_lock, Library};
use crate::records::{add_decision_with, now_millis, replace_pending_tool_offers};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

pub const HOUSE_CSS: &str = include_str!("appkit/house.css");
pub const KIT_JS: &str = include_str!("appkit/kit.js");
const EXAMPLE: &str = include_str!("appkit/example.html");
const GUIDE: &str = include_str!("appkit/GUIDE.md");
const MAX_HTML: usize = 80_000;
const MAX_ROWS: usize = 5_000;
const MAX_ROW_BYTES: usize = 8_000;
const MAX_TABLES: usize = 20;
/// A rough ceiling on notes an app may send (to anyone) in an hour, so a buggy page cannot flood Today and phones.
const NOTES_PER_HOUR: usize = 200;
static ROW_SEQ: AtomicU64 = AtomicU64::new(0);
static NOTES_SENT: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());
type Failure = (u16, String);

fn dir(root: &Path, slug: &str) -> PathBuf {
    root.join("company").join("apps").join(slug)
}

fn valid_slug(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn read_json(p: &Path) -> Option<Value> {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok())
}

fn write(p: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    crate::tools::atomic_write_bytes(p, bytes).map_err(|e| e.to_string())
}

/// The shared stylesheet: the house style plus this company's own colors, font and shape, if set.
pub fn style(root: &Path) -> String {
    let mut css = HOUSE_CSS.to_string();
    let Some(v) = read_json(&root.join("company").join("style.json")) else { return css };
    let block = |m: &Value| -> String {
        m.as_object().map(|o| o.iter().filter_map(|(k, v)| Some(format!("{k}:{};", v.as_str()?))).collect()).unwrap_or_default()
    };
    css.push_str(&format!("\n:root{{{}}}\n@media(prefers-color-scheme:dark){{:root{{{}}}}}\n", block(&v["light"]), block(&v["dark"])));
    css
}

/// Keeps a company style to color-like values on house variables, so a style can never carry code or remote files.
fn clean_tokens(v: &Value) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for (k, val) in v.as_object().ok_or("each of light and dark must be an object of variables")? {
        let s = val.as_str().ok_or("values must be text")?;
        let known = HOUSE_CSS.contains(&format!("{k}:"));
        let name_ok = k.starts_with("--") && k.len() <= 24 && k[2..].bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        let val_ok = s.len() <= 120 && s.chars().all(|c| c.is_ascii_alphanumeric() || " #,.%()'\"_-".contains(c)) && !s.to_ascii_lowercase().contains("url");
        if !known || !name_ok || !val_ok {
            return Err(format!("{k}: only house variables (like --brand, --radius, --font) with plain values can be set"));
        }
        out.insert(k.clone(), json!(s));
    }
    Ok(Value::Object(out))
}

fn tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let open = format!("<{name}");
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = html[at..].find(&open) {
        let s = at + i;
        let e = html[s..].find('>').map_or(html.len(), |e| s + e);
        out.push(&html[s..e]);
        at = e.min(html.len());
        if at >= html.len() {
            break;
        }
    }
    out
}

/// Whether `name(` is called bare while the page never declares `name` (as a variable, function or a pick from Ergon).
fn calls_unbound(html: &str, name: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '$' | '.');
    let b = html.as_bytes();
    let call = format!("{name}(");
    let bare = html.match_indices(&call).any(|(i, _)| i == 0 || !ident(b[i - 1] as char));
    if !bare {
        return false;
    }
    let declared = html.match_indices(name).any(|(i, _)| {
        let (before, after) = (&html[..i], html[i + name.len()..].trim_start());
        let whole = !before.chars().next_back().is_some_and(ident) && !after.starts_with(|c: char| ident(c) && c != '.');
        let fn_decl = before.trim_end().ends_with("function") || before.trim_end().ends_with("async function");
        whole && (fn_decl || after.starts_with("=") && !after.starts_with("==") && !after.starts_with("=>") || pick(html, i))
    });
    !declared
}

/// A `const` with no value (`const rows;`) is a syntax error that blanks the whole page; `for (const x of y)` is fine.
fn const_without_value(html: &str) -> bool {
    html.match_indices("const ").any(|(i, _)| {
        let before = html[..i].chars().next_back();
        let rest = &html[i + 6..];
        let name: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$')).collect();
        let after = rest.trim_start()[name.len()..].trim_start();
        !before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')) && !name.is_empty() && !after.starts_with('=') && !after.starts_with("of ") && !after.starts_with("in ")
    })
}

/// A width or min-width over 360px (outside a media query) pushes a phone sideways.
fn too_wide_for_a_phone(low: &str) -> bool {
    low.match_indices("width:").any(|(i, _)| {
        let before = &low[..i];
        let max = before.ends_with("max-");
        let media = before.strip_suffix("min-").is_some_and(|b| b.ends_with('('));
        let n: String = low[i + 6..].trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
        !max && !media && low[i + 6..].trim_start()[n.len()..].starts_with("px") && n.parse::<u32>().is_ok_and(|v| v > 360)
    })
}

/// Whether the name at `i` sits in a `{ ... } = Ergon` (or `= window.Ergon`, `= K`) pick.
fn pick(html: &str, i: usize) -> bool {
    let Some(open) = html[..i].rfind('{') else { return false };
    let Some(close) = html[i..].find('}') else { return false };
    let (inside, rest) = (&html[open + 1..i + close], html[i + close + 1..].trim_start());
    !inside.contains(['(', ';', '\n']) && rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>")
}

/// Every way a page can miss the house bar that a program can see. Plain-language, one line each.
pub fn lint(html: &str) -> Vec<String> {
    let low = html.to_ascii_lowercase();
    let mut p: Vec<String> = vec![];
    let mut need = |ok: bool, msg: &str| {
        if !ok {
            p.push(msg.to_string());
        }
    };
    need(html.len() <= MAX_HTML, "the page is over 80 KB: keep it smaller by letting the kit do the work");
    need(low.contains("/api/company/appkit/house.css") && low.contains("/api/company/appkit/kit.js"), "link the house style and kit exactly as in the page skeleton");
    need(low.contains("<meta name=\"viewport\""), "add the viewport meta tag so it works on a phone");
    need(low.contains("<h1"), "add one h1 with the app's name");
    need(low.contains("id=\"app\"") && low.contains("mount("), "draw the screen with Ergon.mount(render, [\"table\", ...]) into <div id=\"app\">, so everyone sees the same shared data");
    need(low.contains("id=\"msg\""), "add <p id=\"msg\" class=\"msg\" role=\"status\"></p> so errors have somewhere to show");
    need(low.contains("empty(") || low.contains("class=\"empty\""), "show an empty state with Ergon.empty(...) that says what will appear when there is no data");
    for bad in ["innerhtml", "outerhtml", "insertadjacenthtml", "document.write", "eval(", "new function", "alert(", "confirm(", "prompt(", "font-family"] {
        need(!low.contains(bad), &format!("remove \"{bad}\": build elements with Ergon.el and use the house font and in-page messages"));
    }
    need(!low.contains("http://") && !low.contains("https://") && !low.contains("=\"//"), "remove every web address: an app uses only the house files and its own data");
    // The frame has no network or storage of its own; a page that reaches for one would just be blank or broken.
    for bad in ["fetch(", "xmlhttprequest", "websocket", "eventsource", "localstorage", "sessionstorage", "indexeddb", "document.cookie", "postmessage(", "window.parent", "window.top", "window.open("] {
        need(!low.contains(bad), &format!("remove \"{bad}\": an app keeps and asks everything through Ergon (Ergon.table, Ergon.me, Ergon.people, Ergon.notify)"));
    }
    // Colors only through variables: a color after ":" or inside rgb()/hsl().
    let b = html.as_bytes();
    let mut hex = false;
    for i in (0..b.len()).filter(|&i| b[i] == b'#') {
        let before = html[..i].trim_end().chars().last();
        let run = b[i + 1..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
        let after = b.get(i + 1 + run).copied().unwrap_or(b';');
        if matches!(before, Some(':' | ',' | '(')) && matches!(run, 3 | 4 | 6 | 8) && !after.is_ascii_alphanumeric() {
            hex = true;
        }
    }
    need(!hex && !low.contains("rgb(") && !low.contains("rgba(") && !low.contains("hsl("), "use color variables (var(--ink), var(--ok), var(--warn)...) instead of hex, rgb or hsl colors, so dark mode and company styles work");
    let mut small = false;
    for (i, _) in low.match_indices("font-size:") {
        let n: String = low[i + 10..].trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        small |= low[i + 10..].trim_start()[n.len()..].starts_with("px") && n.parse::<f32>().is_ok_and(|v| v < 12.0);
    }
    need(!small, "nothing a person reads may be under 12px");
    need(!const_without_value(html), "a const needs a value where it is declared (use let for a name you set later): without it the page is blank");
    let tight = low.replace(' ', "");
    need(!["ok", "warn", "bad", "info"].iter().any(|t| tight.contains(&format!("background:var(--{t})")) || tight.contains(&format!("background-color:var(--{t})"))), "a status color (--ok, --warn, --bad, --info) is only for text: for a chosen filter chip give the button class chip and set aria-pressed=\"true\" on the one picked, the house style draws it");
    need(!too_wide_for_a_phone(&low), "no fixed width over 360px: it pushes a phone sideways. Put a wide table in .tablewrap (it scrolls inside its own box) or let boxes wrap in a .grid");
    // A kit helper called by its bare name must be taken from Ergon first, or the page is blank.
    let bare: Vec<&str> = ["el", "icon", "chip", "empty", "heading", "say", "table", "me", "people", "notify", "mount"].into_iter().filter(|h| calls_unbound(html, h)).collect();
    need(bare.is_empty(), &if bare.is_empty() { String::new() } else { format!("{} used without being taken from Ergon: write Ergon.{} or start the script with const {{ {} }} = Ergon;", bare.join(", "), bare[0], bare.join(", ")) });
    let unnamed = ["input", "select", "textarea"].iter().flat_map(|t| tags(&low, t)).any(|t| !t.contains("aria-label") && !t.contains("id=") && !t.contains("type=\"hidden\""));
    need(!unnamed, "every input, select and textarea needs an aria-label (or a label)");
    p
}

/// The page to show: the live one, or the one waiting for a yes when `draft` is set. The house style and kit
/// are written into it, so the locked frame it runs in needs no second request.
pub fn page(root: &Path, slug: &str, draft: bool) -> Option<String> {
    if !valid_slug(slug) {
        return None;
    }
    let html = std::fs::read_to_string(dir(root, slug).join(if draft { "pending.html" } else { "index.html" })).ok()?;
    Some(inline(&html, &style(root)))
}

/// Replaces the page's link to the house style and its script tag for the kit with the files themselves.
fn inline(html: &str, css: &str) -> String {
    let mut out = html.to_string();
    for (file, open, close, body) in [("appkit/house.css", "<link", ">", format!("<style>{css}</style>")), ("appkit/kit.js", "<script", "</script>", format!("<script>{KIT_JS}</script>"))] {
        let at = out.match_indices(open).map(|(i, _)| i).find(|&i| out[i..].find('>').is_some_and(|e| out[i..i + e].contains(file)));
        if let Some(i) = at {
            let end = out[i..].find(close).map_or(out.len(), |e| i + e + close.len());
            out.replace_range(i..end, &body);
        }
    }
    out
}

/// What an app's page may do in its frame: run its own script and style, draw, and nothing else. It has no
/// network, no cookies and no way to reach another page; every request goes through the Ergon window around it.
pub const FRAME_RULES: &str = "sandbox allow-scripts allow-forms; default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'self'";

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

fn valid_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'))
}

fn table_path(root: &Path, slug: &str, table: &str) -> PathBuf {
    dir(root, slug).join("tables").join(format!("{table}.json"))
}

fn bad<T>(code: u16, msg: &str) -> Result<T, Failure> {
    Err((code, msg.to_string()))
}

/// The roles an app is limited to (empty: every signed-in person).
fn roles_of(scope: &Value) -> Vec<String> {
    scope["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect()
}

/// An app a person may use: it exists, it is live (or theirs to preview), and their role is one it is for.
pub fn open(root: &Path, slug: &str, who: &str, role: Role) -> Result<Value, Failure> {
    let Some(meta) = valid_slug(slug).then(|| read_json(&dir(root, slug).join("meta.json"))).flatten() else { return bad(404, "no such app") };
    if meta["status"] != "approved" && !(role.is_admin() || meta["author"] == who) {
        return bad(404, "no such app");
    }
    let roles = roles_of(&meta["scope"]);
    // Whoever asked for the app can always open it, even when they chose a list of roles that leaves their own out.
    if !role.is_admin() && meta["author"] != who && !roles.is_empty() && !roles.iter().any(|r| r == role.as_str()) {
        return Err((403, format!("this app is for {}", roles.join(", "))));
    }
    Ok(meta)
}

/// Whether this person may see (and so change) the row. Everyone sees every row unless the app says "own";
/// administrators see all of them either way, as they can through the company database.
fn visible(meta: &Value, who: &str, role: Role, row: &Value) -> bool {
    role.is_admin() || meta["scope"]["rows"] != "own" || row["_by"] == who
}

fn read_table(root: &Path, slug: &str, table: &str) -> Value {
    read_json(&table_path(root, slug, table)).unwrap_or_else(|| json!({ "rev": 0, "rows": [] }))
}

/// A row as people give it: an object of plain fields. Fields starting with "_" belong to Ergon and are dropped.
fn clean_row(v: &Value) -> Result<Map<String, Value>, Failure> {
    let Some(o) = v.as_object() else { return bad(400, "a row is an object of fields") };
    let out: Map<String, Value> = o.iter().filter(|(k, _)| !k.starts_with('_')).map(|(k, v)| (k.clone(), v.clone())).collect();
    if out.keys().any(|k| k.len() > 60) {
        return bad(400, "field names are 60 characters at most");
    }
    if Value::Object(out.clone()).to_string().len() > MAX_ROW_BYTES {
        return bad(413, "a row holds about 8 KB at most");
    }
    Ok(out)
}

fn new_id() -> String {
    format!("r{}-{}", now_millis(), ROW_SEQ.fetch_add(1, Ordering::Relaxed))
}

/// One change to one table, under that table's own lock. Returns the new revision and what `f` returned.
fn edit<R>(root: &Path, slug: &str, table: &str, who: &str, role: Role, f: impl FnOnce(&mut Vec<Value>, &Value) -> Result<R, Failure>) -> Result<(u64, R), Failure> {
    let meta = open(root, slug, who, role)?;
    if !valid_name(table) {
        return bad(400, "a table name is lowercase letters, digits, - or _");
    }
    let path = table_path(root, slug, table);
    lock_file!(path);
    if !path.exists() && std::fs::read_dir(path.parent().unwrap_or(&path)).map_or(0, |d| d.count()) >= MAX_TABLES {
        return bad(413, "an app holds 20 tables at most");
    }
    let t = read_json(&path).unwrap_or_else(|| json!({ "rev": 0, "rows": [] }));
    let mut rows: Vec<Value> = t["rows"].as_array().cloned().unwrap_or_default();
    let out = f(&mut rows, &meta)?;
    let rev = t["rev"].as_u64().unwrap_or(0) + 1;
    write(&path, json!({ "rev": rev, "rows": rows }).to_string().as_bytes()).map_err(|e| (500, e))?;
    Ok((rev, out))
}

/// The rows this person may see. With `have` set to the revision they already hold, an unchanged table answers `same`.
pub fn rows_list(root: &Path, slug: &str, table: &str, who: &str, role: Role, have: Option<u64>) -> Result<Value, Failure> {
    let meta = open(root, slug, who, role)?;
    if !valid_name(table) {
        return bad(400, "a table name is lowercase letters, digits, - or _");
    }
    let t = read_table(root, slug, table);
    let rev = t["rev"].as_u64().unwrap_or(0);
    if have == Some(rev) {
        return Ok(json!({ "rev": rev, "same": true }));
    }
    let rows: Vec<&Value> = t["rows"].as_array().into_iter().flatten().filter(|r| visible(&meta, who, role, r)).collect();
    Ok(json!({ "rev": rev, "rows": rows }))
}

/// Adds rows. Each is stamped with who added it and when; an `id` is made unless the row brings its own.
pub fn rows_add(root: &Path, slug: &str, table: &str, who: &str, role: Role, new: &[Value]) -> Result<Value, Failure> {
    if new.is_empty() || new.len() > 500 {
        return bad(400, "add between 1 and 500 rows at a time");
    }
    let (rev, added) = edit(root, slug, table, who, role, |all, _| {
        if all.len() + new.len() > MAX_ROWS {
            return bad(413, "this table is full (5,000 rows)");
        }
        let mut added = vec![];
        for r in new {
            let mut o = clean_row(r)?;
            let id = o.remove("id").map_or_else(|| Some(new_id()), |v| v.as_str().filter(|s| valid_id(s)).map(str::to_string));
            let Some(id) = id else { return bad(400, "an id is letters, digits and - _ . : up to 64 long") };
            if all.iter().any(|x| x["id"] == id.as_str()) {
                return bad(409, "a row with that id is already there");
            }
            let mut row = Map::new();
            row.insert("id".into(), json!(id));
            row.extend(o);
            row.insert("_by".into(), json!(who));
            row.insert("_at".into(), json!(now_millis()));
            all.push(Value::Object(row.clone()));
            added.push(Value::Object(row));
        }
        Ok(added)
    })?;
    Ok(json!({ "rev": rev, "rows": added }))
}

/// Changes fields of one row; a field set to null is removed. Only rows this person may see can be changed.
pub fn rows_set(root: &Path, slug: &str, table: &str, who: &str, role: Role, id: &str, fields: &Value) -> Result<Value, Failure> {
    let mut patch = clean_row(fields)?;
    patch.remove("id");
    let (rev, row) = edit(root, slug, table, who, role, |all, meta| {
        let Some(row) = all.iter_mut().find(|r| r["id"] == id && visible(meta, who, role, r)) else { return bad(404, "no such row") };
        let o = row.as_object_mut().expect("rows are objects");
        for (k, v) in patch {
            if v.is_null() {
                o.remove(&k);
            } else {
                o.insert(k, v);
            }
        }
        if row.to_string().len() > MAX_ROW_BYTES {
            return bad(413, "a row holds about 8 KB at most");
        }
        Ok(row.clone())
    })?;
    Ok(json!({ "rev": rev, "row": row }))
}

pub fn rows_remove(root: &Path, slug: &str, table: &str, who: &str, role: Role, id: &str) -> Result<Value, Failure> {
    let (rev, ()) = edit(root, slug, table, who, role, |all, meta| {
        let before = all.len();
        all.retain(|r| !(r["id"] == id && visible(meta, who, role, r)));
        if all.len() == before { bad(404, "no such row") } else { Ok(()) }
    })?;
    Ok(json!({ "rev": rev }))
}

/// Writes the example rows an app starts with: `{"jobs": [{...}], "crews": [...]}`, one table per key.
fn seed_tables(root: &Path, slug: &str, who: &str, seed: &Value) -> Result<(), String> {
    let tables = seed.as_object().filter(|o| !o.is_empty() && o.len() <= MAX_TABLES).ok_or("seed is an object with one key per table, each an array of example rows")?;
    let mut files = vec![];
    for (name, rows) in tables {
        let rows = rows.as_array().filter(|r| r.len() <= MAX_ROWS).ok_or_else(|| format!("seed.{name} must be an array of example rows (5,000 at most)"))?;
        if !valid_name(name) {
            return Err(format!("seed.{name}: a table name is lowercase letters, digits, - or _"));
        }
        let mut out = vec![];
        for r in rows {
            let mut o = clean_row(r).map_err(|e| format!("seed.{name}: {}", e.1))?;
            let id = o.remove("id").and_then(|v| v.as_str().filter(|s| valid_id(s)).map(str::to_string)).unwrap_or_else(new_id);
            let mut row = Map::new();
            row.insert("id".into(), json!(id));
            row.extend(o);
            row.insert("_by".into(), json!(who));
            row.insert("_at".into(), json!(now_millis()));
            // The page marks these as examples, with one button to clear them.
            row.insert("_example".into(), json!(true));
            out.push(Value::Object(row));
        }
        files.push((name, out));
    }
    for (name, rows) in files {
        write(&table_path(root, slug, name), json!({ "rev": 1, "rows": rows }).to_string().as_bytes())?;
    }
    Ok(())
}

/// The rows of every company app this person may use, each tagged with its app and table: the `apps` table of the company database.
pub fn query(root: &Path, who: &str, role: Role, q: Option<&str>, limit: usize) -> (usize, Vec<Value>) {
    let (mut total, mut out) = (0, vec![]);
    let mut slugs: Vec<String> = std::fs::read_dir(root.join("company").join("apps")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    slugs.sort();
    for slug in slugs {
        let Ok(meta) = open(root, &slug, who, role) else { continue };
        let mut tables: Vec<String> = std::fs::read_dir(dir(root, &slug).join("tables")).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()?.strip_suffix(".json").map(str::to_string)).collect();
        tables.sort();
        for t in tables {
            for r in read_table(root, &slug, &t)["rows"].as_array().into_iter().flatten().filter(|r| visible(&meta, who, role, r)) {
                let mut r = r.clone();
                r["_app"] = meta["name"].clone();
                r["_table"] = json!(t);
                if q.is_none_or(|q| crate::company_db::value_matches_query(&r, q)) {
                    total += 1;
                    if out.len() < limit {
                        out.push(r);
                    }
                }
            }
        }
    }
    (total, out)
}

/// Who a note goes to: a person's id, a role (everyone with it), or nobody named, which means the app's owner.
pub fn recipients(people: &[crate::Person], owner: &str, to: &str) -> Result<Vec<crate::Person>, Failure> {
    let to = to.trim();
    let hit: Vec<crate::Person> = if to.is_empty() {
        people.iter().filter(|p| p.id == owner).cloned().collect()
    } else if let Some(r) = Role::parse_strict(to) {
        // A role nobody holds yet is not the app's mistake: the note simply reaches no one.
        return Ok(people.iter().filter(|p| Role::parse_strict(&p.role) == Some(r)).take(100).cloned().collect());
    } else {
        people.iter().filter(|p| p.id == to).cloned().collect()
    };
    if hit.is_empty() { bad(400, "no such person or role to tell") } else { Ok(hit) }
}

/// Counts `n` notes against this app's hourly allowance; false when it has used it up.
pub fn allow_notes(slug: &str, n: usize) -> bool {
    let now = now_millis();
    let mut sent = NOTES_SENT.lock().unwrap_or_else(|e| e.into_inner());
    sent.retain(|(_, t)| now.saturating_sub(*t) < 3_600_000);
    if sent.iter().filter(|(s, _)| s == slug).count() + n > NOTES_PER_HOUR {
        return false;
    }
    sent.extend((0..n).map(|_| (slug.to_string(), now)));
    true
}

fn role_list(v: &Value) -> Result<Vec<String>, String> {
    let Some(list) = v.as_array() else { return Ok(vec![]) };
    list.iter().map(|r| r.as_str().and_then(Role::parse_strict).map(|r| r.as_str().to_string()).ok_or_else(|| format!("roles are some of: {}", Role::ALL.join(", ")))).collect()
}

/// Agent tool `company_app`: guide | example | build | rows | style.
pub fn tool(cfg: &crate::Config, root: &Path, role: Role, person: &str, args: &Value) -> Result<String, String> {
    let is_admin = role.is_admin();
    let slug_of = |name: &str| -> Result<String, String> {
        let slug: String = crate::slugify(name).chars().take(64).collect::<String>().trim_end_matches('-').to_string();
        if valid_slug(&slug) { Ok(slug) } else { Err("that name can't be used: use words and numbers".into()) }
    };
    match args["action"].as_str().unwrap_or("guide") {
        "guide" => Ok(GUIDE.to_string()),
        "example" => Ok(EXAMPLE.to_string()),
        "style" => {
            if !is_admin {
                return Err("only an admin can change the company's app style".into());
            }
            let v = json!({ "light": clean_tokens(&args["light"])?, "dark": if args["dark"].is_null() { json!({}) } else { clean_tokens(&args["dark"])? } });
            write(&root.join("company").join("style.json"), v.to_string().as_bytes())?;
            Ok("saved: every company app now uses this style".into())
        }
        // Fills or changes an app's records for someone, in their own scope. Reading goes through query_company_db table=apps.
        "rows" => {
            let name = args["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("rows needs args.name (the app)")?;
            let (slug, table) = (slug_of(name)?, args["table"].as_str().unwrap_or(""));
            let list = |k: &str| args[k].as_array().cloned().unwrap_or_default();
            let (add, set, remove) = (list("add"), list("set"), list("remove"));
            if add.is_empty() && set.is_empty() && remove.is_empty() {
                return Err(format!("rows needs add, set or remove. To read an app's rows use query_company_db with table \"apps\" and query \"{name}\"."));
            }
            if !add.is_empty() {
                rows_add(root, &slug, table, person, role, &add).map_err(|e| e.1)?;
            }
            for s in &set {
                rows_set(root, &slug, table, person, role, s["id"].as_str().unwrap_or(""), s).map_err(|e| e.1)?;
            }
            for id in remove.iter().filter_map(Value::as_str) {
                rows_remove(root, &slug, table, person, role, id).map_err(|e| e.1)?;
            }
            Ok(format!("in {name} / {table}: added {}, changed {}, removed {}", add.len(), set.len(), remove.len()))
        }
        "build" => {
            let name = args["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("build needs args.name")?;
            let html = args["html"].as_str().ok_or("build needs args.html (the whole page)")?;
            let slug = slug_of(name)?;
            // In a chat the first build is refused until the person has sent an earlier message, so they are always asked first.
            if args["_turns"].as_u64() == Some(0) {
                return Err("ask first: nothing was built. Reply now with {\"done\": true, \"summary\": \"<your questions>\"}: at most 3 plain questions covering who uses it and what they decide from it, the real names and values they use today (customers, people, tools, vendors, statuses, a typical row), and what their current sheet or whiteboard looks like. Call build only after they answer, and put their real names in the seed instead of inventing any.".into());
            }
            let problems = lint(html);
            if !problems.is_empty() {
                return Err(format!("not ready: fix these and call build again:\n- {}", problems.join("\n- ")));
            }
            let d = dir(root, &slug);
            let old = read_json(&d.join("meta.json"));
            if old.as_ref().is_some_and(|m| m["author"] != person && m["status"] == "approved") && !is_admin {
                return Err("an app with this name already belongs to someone else: pick another name".into());
            }
            // Who may use it and whether people see each other's rows: asked for now, in force once the person says yes.
            let rows = match args["rows"].as_str() {
                None | Some("everyone") => "everyone",
                Some("own") => "own",
                Some(_) => return Err("rows is \"everyone\" (the default) or \"own\" (each person sees only the rows they added)".into()),
            };
            let scope = json!({ "rows": rows, "roles": role_list(&args["roles"])? });
            if !d.join("tables").exists() {
                seed_tables(root, &slug, person, args.get("seed").unwrap_or(&Value::Null)).map_err(|e| format!("build needs args.seed: {e}"))?;
            }
            let desc: String = args["description"].as_str().unwrap_or("").chars().take(300).collect();
            write(&d.join("pending.html"), html.as_bytes())?;
            let version = old.as_ref().and_then(|m| m["version"].as_u64()).unwrap_or(0);
            let status = old.as_ref().map_or("pending", |m| m["status"].as_str().unwrap_or("pending")).to_string();
            let live = old.as_ref().map_or(json!({ "rows": "everyone", "roles": [] }), |m| m["scope"].clone());
            let meta = json!({ "name": name, "description": desc, "author": person, "version": version, "status": status, "updated": now_millis(), "scope": live, "pending_scope": scope });
            write(&d.join("meta.json"), meta.to_string().as_bytes())?;
            let preview = format!("/api/company/apps/{slug}/?draft=1");
            replace_pending_tool_offers(&cfg.data_dir, name);
            let who_for = match scope["roles"].as_array().map(Vec::as_slice) {
                Some([]) | None => String::new(),
                Some(r) => format!(" for {}", r.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")),
            };
            add_decision_with(
                &cfg.data_dir,
                "tool_offer",
                &format!("Would this help? {name}"),
                None,
                args["_thread"].as_str().unwrap_or(""),
                json!({
                    "detail": format!("{} {}Say yes to share it with the company.", if desc.is_empty() { String::new() } else { format!("{}.", desc.trim_end_matches('.')) }, if rows == "own" { format!("Each person sees only their own rows{who_for}. ") } else if who_for.is_empty() { String::new() } else { format!("It is{who_for}. ") }),
                    "severity": "info", "app_slug": slug, "tool_name": name, "description": desc, "preview_url": preview,
                }),
            );
            Ok(format!("built \"{name}\" and checked it against the house style. Your person has a \"Would this help?\" card with a Preview button (do not show them any address); it is NOT shared with the company until they say yes. Tell them in one sentence what it shows."))
        }
        other => Err(format!("unknown action \"{other}\": use guide, example, build, rows or style")),
    }
}

/// An approved or denied app offer: approved puts the page live and into the company library.
pub fn settle(root: &Path, person_data_dir: &Path, library: &mut Library, decision: &Value, approve: bool) -> String {
    let slug = decision["app_slug"].as_str().unwrap_or("");
    if !valid_slug(slug) {
        return "Could not settle this app: it has no name.".into();
    }
    let d = dir(root, slug);
    let Some(mut meta) = read_json(&d.join("meta.json")) else { return "Could not settle this app: it was not found.".into() };
    let name = meta["name"].as_str().unwrap_or(slug).to_string();
    let pending_scope = meta.as_object_mut().and_then(|m| m.remove("pending_scope"));
    if !approve {
        let _ = std::fs::remove_file(d.join("pending.html"));
        let _ = write(&d.join("meta.json"), meta.to_string().as_bytes());
        return "You said no — the app was not shared.".into();
    }
    let Ok(html) = std::fs::read(d.join("pending.html")) else { return format!("\"{name}\" is already live.") };
    if let Err(e) = write(&d.join("index.html"), &html) {
        return format!("Approved, but the app could not be saved: {e}");
    }
    let _ = std::fs::remove_file(d.join("pending.html"));
    meta["status"] = json!("approved");
    meta["version"] = json!(meta["version"].as_u64().unwrap_or(0) + 1);
    if let Some(scope) = pending_scope {
        meta["scope"] = scope;
    }
    let _ = write(&d.join("meta.json"), meta.to_string().as_bytes());
    let url = format!("/api/company/apps/{slug}/");
    // Colleagues find it in their suite without pressing "Use this", unless it is for some roles only.
    let for_everyone = meta["scope"]["roles"].as_array().is_none_or(|r| r.is_empty());
    match library.publish_hosted_app(Some(slug), &name, meta["description"].as_str().unwrap_or(""), &url, "", String::new(), vec![], meta["author"].as_str().unwrap_or("ergon"), for_everyone) {
        Ok(item) => {
            library.save(root);
            with_suite_lock(person_data_dir, || {
                let mut s = load_suite(person_data_dir);
                s.install(&item.id);
                save_suite(person_data_dir, &s);
            });
            format!("Approved and installed \"{name}\": it is in the company library now.")
        }
        Err(e) => format!("Approved, but {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> String {
        EXAMPLE.to_string()
    }

    #[test]
    fn the_example_page_meets_its_own_bar() {
        assert_eq!(lint(&good()), Vec::<String>::new());
    }

    #[test]
    fn each_house_rule_is_enforced() {
        let g = good();
        let take = "const { el, icon, chip, empty, table, notify, mount } = Ergon;";
        let cases = [
            g.replace("</main>", "<style>p{color:#ff0000}</style></main>"),
            g.replace("</main>", "<style>p{background:rgb(1,2,3)}</style></main>"),
            g.replace("</main>", "<style>p{font-size:10px}</style></main>"),
            g.replace("</main>", "<style>p{font-family:Comic Sans MS}</style></main>"),
            g.replace("</main>", "<img src=\"https://x.test/a.png\">"),
            g.replace("</main>", "<input name=\"q\"></main>"),
            g.replace("mount(d", "x.innerHTML=1;mount(d"),
            g.replace("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">", ""),
            g.replace("<h1>", "<h2>"),
            g.replace(take, ""),
            g.replace(take, "const { el, icon, chip, empty, notify, mount } = Ergon;"),
            g.replace("empty(", "nothing("),
            // The frame has no network or storage of its own.
            g.replace("const jobs", "fetch('/api/x');const jobs"),
            g.replace("const jobs", "localStorage.setItem('a','b');const jobs"),
            g.replace("const jobs", "window.parent.postMessage(1,'*');const jobs"),
            // Two ways a model-written page breaks in a browser that a program can see.
            g.replace("const jobs", "const rows;const jobs"),
            g.replace("</main>", "<style>.wide{min-width:700px}</style></main>"),
            // A status color is for text: as a background it left dark text on dark amber.
            g.replace("</main>", "<style>.on{background: var(--warn)}</style></main>"),
        ];
        for (i, c) in cases.iter().enumerate() {
            assert!(!lint(c).is_empty(), "case {i} was not caught");
        }
        // Taking helpers from Ergon in any usual way is fine.
        for pick in [take, "var K = window.Ergon, el = K.el, icon = K.icon, chip = K.chip, empty = K.empty, table = K.table, notify = K.notify, mount = K.mount;", "function el(){} const { icon, chip, empty, table, notify, mount } = window.Ergon;"] {
            assert!(lint(&g.replace(take, pick)).is_empty(), "{pick}");
        }
        // Selectors that look like short hex colors are fine.
        assert!(lint(&g.replace("</main>", "<style>#add{margin:0}</style></main>")).is_empty());
    }

    #[test]
    fn style_only_accepts_house_variables() {
        assert!(clean_tokens(&json!({ "--brand": "#0a5", "--radius": "6px" })).is_ok());
        assert!(clean_tokens(&json!({ "--brand": "url(https://x.test/a)" })).is_err());
        assert!(clean_tokens(&json!({ "--evil": "red" })).is_err());
        assert!(clean_tokens(&json!({ "--brand": "red;}body{display:none" })).is_err());
    }

    #[test]
    fn the_served_page_carries_the_kit_and_needs_no_second_request() {
        let page = inline(&good(), "body{margin:0}");
        assert!(!page.contains("/api/company/appkit/") && page.contains("<style>body{margin:0}</style>") && page.contains("window.Ergon = {"));
        assert!(page.contains("</script><p") || page.contains("</head>"), "the rest of the page is untouched");
    }

    struct Box {
        root: PathBuf,
        cfg: crate::Config,
    }

    fn company(label: &str) -> Box {
        let root = std::env::temp_dir().join(format!("ergon-appkit-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = crate::Config { data_dir: root.join("p"), workspace_dir: root.join("p/ws"), memory_path: root.join("p/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        Box { root, cfg }
    }

    /// Builds an app as `sam` and says yes to it, the way the person's card does.
    fn live(b: &Box, name: &str, extra: Value) -> String {
        let mut args = json!({ "action": "build", "name": name, "description": "d", "html": good(), "seed": { "jobs": [{ "title": "Pour", "status": "open" }] } });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        tool(&b.cfg, &b.root, Role::Member, "sam", &args).unwrap();
        let d = crate::records::load_decisions(&b.cfg.data_dir).into_iter().rev().find(|d| d["app_slug"].is_string()).unwrap();
        let mut lib = Library::default();
        assert!(settle(&b.root, &b.cfg.data_dir, &mut lib, &d, true).starts_with("Approved and installed"));
        let slug = d["app_slug"].as_str().unwrap().to_string();
        let everyone = extra.get("roles").is_none();
        assert_eq!(lib.get(&slug).unwrap().auto_install, everyone, "colleagues find an app for everyone in their suite without pressing Use this");
        slug
    }

    #[test]
    fn build_stages_then_approval_publishes_and_the_scope_comes_with_the_yes() {
        let b = company("stage");
        let args = json!({ "action": "build", "name": "Job board", "description": "Jobs by line", "html": good(), "seed": { "jobs": [] }, "rows": "own", "roles": ["office"] });
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &args).unwrap().contains("NOT shared"));
        assert!(page(&b.root, "job-board", false).is_none() && page(&b.root, "job-board", true).is_some());
        // Nobody but the author and an administrator can open it before the yes.
        assert_eq!(open(&b.root, "job-board", "lena", Role::Office).unwrap_err().0, 404);
        assert!(open(&b.root, "job-board", "sam", Role::Member).is_ok() && open(&b.root, "job-board", "root", Role::Admin).is_ok());
        let d = crate::records::load_decisions(&b.cfg.data_dir).pop().unwrap();
        assert!(d["detail"].as_str().unwrap().contains("only their own rows for office"));
        assert!(!d["summary"].as_str().unwrap().contains("tool") && !d["detail"].as_str().unwrap().contains("preview"), "the card says the name once and no \"tool\"");
        let mut lib = Library::default();
        assert!(settle(&b.root, &b.cfg.data_dir, &mut lib, &d, true).starts_with("Approved and installed"));
        assert!(!lib.get("job-board").unwrap().auto_install, "an app for some roles is not put in everyone's suite");
        assert_eq!(lib.get("job-board").unwrap().url, "/api/company/apps/job-board/");
        assert!(open(&b.root, "job-board", "lena", Role::Office).is_ok());
        assert_eq!(open(&b.root, "job-board", "bob", Role::Member).unwrap_err().0, 403, "a role the app is not for is told so");
        assert!(open(&b.root, "job-board", "sam", Role::Member).is_ok(), "whoever asked for the app can always open it");
        // The ask comes first, and a page that misses the bar is refused with the list.
        let chat = |turns: u64| json!({ "action": "build", "name": "Asked", "html": good(), "seed": { "t": [] }, "_turns": turns });
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &chat(0)).unwrap_err().starts_with("ask first"));
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &chat(1)).is_ok());
        let bad = json!({ "action": "build", "name": "x", "html": "<p>hi</p>", "seed": {} });
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &bad).unwrap_err().contains("not ready"));
        let no_seed = json!({ "action": "build", "name": "Bare", "html": good() });
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &no_seed).unwrap_err().contains("seed"));
        assert!(tool(&b.cfg, &b.root, Role::Member, "sam", &json!({ "action": "build", "name": "Odd", "html": good(), "seed": { "t": [] }, "roles": ["boss"] })).is_err());
    }

    #[test]
    fn rows_are_stamped_scoped_and_never_cross_from_one_app_to_another() {
        let b = company("rows");
        let board = live(&b, "Job board", json!({}));
        let sheets = live(&b, "Timesheets", json!({ "rows": "own" }));
        // A shared board: everyone sees the seed and each other's rows, and can change them.
        let seen = |slug: &str, who: &str, role: Role| rows_list(&b.root, slug, "jobs", who, role, None).unwrap()["rows"].as_array().unwrap().len();
        assert_eq!(seen(&board, "lena", Role::Office), 1);
        assert_eq!(rows_list(&b.root, &board, "jobs", "lena", Role::Office, None).unwrap()["rows"][0]["_example"], true, "seed rows are marked as examples");
        let added = rows_add(&b.root, &board, "jobs", "lena", Role::Office, &[json!({ "title": "Frame", "_by": "sam", "id": "j1" })]).unwrap();
        let row = &added["rows"][0];
        assert!(row["_by"] == "lena" && row["id"] == "j1", "who added a row is Ergon's word, not the page's");
        assert_eq!(seen(&board, "sam", Role::Member), 2);
        assert!(rows_set(&b.root, &board, "jobs", "sam", Role::Member, "j1", &json!({ "status": "done", "_by": "sam" })).is_ok());
        assert_eq!(rows_list(&b.root, &board, "jobs", "sam", Role::Member, None).unwrap()["rows"][1]["_by"], "lena");
        // Another app's rows are not there, in a table of the same name or any other.
        assert_eq!(seen(&sheets, "lena", Role::Office), 0);
        assert!(rows_list(&b.root, &sheets, "jobs", "root", Role::Admin, None).unwrap()["rows"].as_array().unwrap().iter().all(|r| r["title"] == "Pour"));
        assert_eq!(rows_list(&b.root, &board, "sheets", "lena", Role::Office, None).unwrap()["rows"].as_array().unwrap().len(), 0);
        // "own": each person sees and changes only what they added; an administrator sees all.
        rows_add(&b.root, &sheets, "jobs", "lena", Role::Office, &[json!({ "title": "Mon 8h" })]).unwrap();
        rows_add(&b.root, &sheets, "jobs", "bob", Role::Member, &[json!({ "title": "Tue 6h" })]).unwrap();
        assert_eq!((seen(&sheets, "lena", Role::Office), seen(&sheets, "bob", Role::Member), seen(&sheets, "sam", Role::Member), seen(&sheets, "root", Role::Admin)), (1, 1, 1, 3));
        let bobs = rows_list(&b.root, &sheets, "jobs", "bob", Role::Member, None).unwrap()["rows"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(rows_set(&b.root, &sheets, "jobs", "lena", Role::Office, &bobs, &json!({ "title": "x" })).unwrap_err().0, 404);
        assert_eq!(rows_remove(&b.root, &sheets, "jobs", "lena", Role::Office, &bobs).unwrap_err().0, 404);
        assert!(rows_remove(&b.root, &sheets, "jobs", "bob", Role::Member, &bobs).is_ok());
        // The company database shows each person the same rows they would see in the app, tagged with it.
        let (n, rows) = query(&b.root, "lena", Role::Office, Some("mon 8h"), 50);
        assert!(n == 1 && rows[0]["_app"] == "Timesheets" && rows[0]["_table"] == "jobs");
        assert_eq!(query(&b.root, "bob", Role::Member, Some("mon 8h"), 50).0, 0);
        // Careless input is refused, not stored.
        assert_eq!(rows_add(&b.root, &board, "jobs", "lena", Role::Office, &[json!({ "id": "j1" })]).unwrap_err().0, 409);
        assert_eq!(rows_add(&b.root, &board, "jobs", "lena", Role::Office, &[json!({ "id": "a/b" })]).unwrap_err().0, 400);
        assert_eq!(rows_add(&b.root, &board, "../x", "lena", Role::Office, &[json!({})]).unwrap_err().0, 400);
        assert_eq!(rows_add(&b.root, &board, "jobs", "lena", Role::Office, &[json!({ "big": "x".repeat(9000) })]).unwrap_err().0, 413);
        assert_eq!(rows_list(&b.root, "nope", "jobs", "lena", Role::Office, None).unwrap_err().0, 404);
        // An unchanged table answers "same" to a page that already has it.
        let rev = rows_list(&b.root, &board, "jobs", "lena", Role::Office, None).unwrap()["rev"].as_u64().unwrap();
        assert_eq!(rows_list(&b.root, &board, "jobs", "lena", Role::Office, Some(rev)).unwrap()["same"], true);
        // The agent fills an app in its own person's scope.
        let by_agent = json!({ "action": "rows", "name": "Job board", "table": "jobs", "add": [{ "title": "Paint" }], "set": [{ "id": "j1", "status": "ready" }], "remove": [] });
        assert!(tool(&b.cfg, &b.root, Role::Office, "lena", &by_agent).unwrap().contains("added 1, changed 1"));
        assert!(tool(&b.cfg, &b.root, Role::Office, "lena", &json!({ "action": "rows", "name": "Job board", "table": "jobs" })).unwrap_err().contains("query_company_db"));
    }

    #[test]
    fn notes_go_to_a_person_a_role_or_the_owner_and_an_app_cannot_flood() {
        let p = |id: &str, role: &str| crate::Person { id: id.into(), name: id.into(), role: role.into() };
        let people = [p("sam", "member"), p("lena", "office"), p("kim", "office"), p("root", "admin")];
        let ids = |to: &str| recipients(&people, "sam", to).map(|v| v.into_iter().map(|p| p.id).collect::<Vec<_>>());
        assert_eq!(ids("").unwrap(), ["sam"]);
        assert_eq!(ids("office").unwrap(), ["lena", "kim"]);
        assert_eq!(ids("root").unwrap(), ["root"]);
        assert!(ids("nobody").is_err(), "a name that is no person and no role is a mistake in the page");
        assert!(ids("pm").unwrap().is_empty(), "a role nobody holds reaches no one");
        assert!(allow_notes("flood-test", NOTES_PER_HOUR - 1) && allow_notes("flood-test", 1) && !allow_notes("flood-test", 1));
        assert!(allow_notes("another-app", 1));
    }
}
