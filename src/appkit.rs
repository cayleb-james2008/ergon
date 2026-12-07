//! Company apps: one house style, one data document per app, and the build step agents use.
//!
//! An app is a single html page under `<root>/company/apps/<slug>/`. It links the shared
//! `house.css` and `kit.js` (so every app looks like Ergon and a company can restyle all of them
//! in one place) and keeps its state in one JSON document with a revision, so two people editing
//! at once never overwrite each other. A new or changed page waits for the person's "Would this
//! help?" yes before it goes live in the company library.

use crate::library::{load_suite, save_suite, with_suite_lock, Library};
use crate::records::{add_decision_with, now_millis, replace_pending_tool_offers};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const HOUSE_CSS: &str = include_str!("appkit/house.css");
pub const KIT_JS: &str = include_str!("appkit/kit.js");
const EXAMPLE: &str = include_str!("appkit/example.html");
const GUIDE: &str = include_str!("appkit/GUIDE.md");
const MAX_HTML: usize = 80_000;
const MAX_DATA: usize = 500_000;
static LOCK: Mutex<()> = Mutex::new(());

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
    need(low.contains("id=\"app\"") && low.contains("mount("), "draw the screen with Ergon.mount(render) into <div id=\"app\">, so everyone sees the same shared data");
    need(low.contains("id=\"msg\""), "add <p id=\"msg\" class=\"msg\" role=\"status\"></p> so errors have somewhere to show");
    need(low.contains("empty(") || low.contains("class=\"empty\""), "show an empty state with Ergon.empty(...) that says what will appear when there is no data");
    for bad in ["innerhtml", "outerhtml", "insertadjacenthtml", "document.write", "eval(", "new function", "alert(", "confirm(", "prompt(", "font-family"] {
        need(!low.contains(bad), &format!("remove \"{bad}\": build elements with Ergon.el and use the house font and in-page messages"));
    }
    need(!low.contains("http://") && !low.contains("https://") && !low.contains("=\"//"), "remove every web address: an app uses only the house files and its own data");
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
    // A kit helper called by its bare name must be taken from Ergon first, or the page is blank.
    let bare: Vec<&str> = ["el", "icon", "chip", "empty", "heading", "say", "save", "mount"].into_iter().filter(|h| calls_unbound(html, h)).collect();
    need(bare.is_empty(), &if bare.is_empty() { String::new() } else { format!("{} used without being taken from Ergon: write Ergon.{} or start the script with const {{ {} }} = Ergon;", bare.join(", "), bare[0], bare.join(", ")) });
    let unnamed = ["input", "select", "textarea"].iter().flat_map(|t| tags(&low, t)).any(|t| !t.contains("aria-label") && !t.contains("id=") && !t.contains("type=\"hidden\""));
    need(!unnamed, "every input, select and textarea needs an aria-label (or a label)");
    p
}

/// The page to show: the live one, or the one waiting for a yes when `draft` is set.
pub fn page(root: &Path, slug: &str, draft: bool) -> Option<String> {
    if !valid_slug(slug) {
        return None;
    }
    let d = dir(root, slug);
    std::fs::read_to_string(d.join(if draft { "pending.html" } else { "index.html" })).ok()
}

pub fn data_get(root: &Path, slug: &str) -> Option<Value> {
    valid_slug(slug).then(|| read_json(&dir(root, slug).join("data.json")))?
}

/// Replaces the data when `expected` is the revision the writer read; otherwise says "conflict".
pub fn data_put(root: &Path, slug: &str, data: &Value, expected: u64) -> Result<u64, String> {
    if !valid_slug(slug) || !dir(root, slug).join("meta.json").exists() {
        return Err("no such app".into());
    }
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    if bytes.len() > MAX_DATA {
        return Err("too much data for one app (500 KB)".into());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    {
        let p = dir(root, slug).join("data.json");
        let cur = read_json(&p).map_or(0, |v| v["revision"].as_u64().unwrap_or(0));
        if cur != expected {
            return Err("conflict: someone saved first".into());
        }
        write(&p, &serde_json::to_vec(&json!({ "revision": cur + 1, "data": data })).unwrap_or_default())?;
        Ok(cur + 1)
    }
}

/// Agent tool `company_app`: guide | example | build | style.
pub fn tool(cfg: &crate::Config, root: &Path, is_admin: bool, person: &str, args: &Value) -> Result<String, String> {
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
        "build" => {
            let name = args["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("build needs args.name")?;
            let html = args["html"].as_str().ok_or("build needs args.html (the whole page)")?;
            let slug: String = crate::slugify(name).chars().take(64).collect::<String>().trim_end_matches('-').to_string();
            if !valid_slug(&slug) {
                return Err("that name can't be used: use words and numbers".into());
            }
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
            if !d.join("data.json").exists() {
                let seed = args.get("seed").filter(|s| s.is_object()).ok_or("build needs args.seed: an object of example data (a few believable records) so the first screen is full")?;
                if serde_json::to_vec(seed).map_or(0, |b| b.len()) > MAX_DATA {
                    return Err("seed is too large".into());
                }
                write(&d.join("data.json"), json!({ "revision": 1, "data": seed }).to_string().as_bytes())?;
            }
            let desc: String = args["description"].as_str().unwrap_or("").chars().take(300).collect();
            write(&d.join("pending.html"), html.as_bytes())?;
            let version = old.as_ref().and_then(|m| m["version"].as_u64()).unwrap_or(0);
            let status = old.as_ref().map_or("pending", |m| m["status"].as_str().unwrap_or("pending")).to_string();
            let meta = json!({ "name": name, "description": desc, "author": person, "version": version, "status": status, "updated": now_millis() });
            write(&d.join("meta.json"), meta.to_string().as_bytes())?;
            let preview = format!("/api/company/apps/{slug}/?draft=1");
            replace_pending_tool_offers(&cfg.data_dir, name);
            add_decision_with(
                &cfg.data_dir,
                "tool_offer",
                &format!("Would this help? New tool: {name}"),
                None,
                args["_thread"].as_str().unwrap_or(""),
                json!({
                    "detail": format!("{} Open the preview, then say yes to share it in the company library.", if desc.is_empty() { String::new() } else { format!("{}.", desc.trim_end_matches('.')) }),
                    "severity": "info", "app_slug": slug, "tool_name": name, "description": desc, "preview_url": preview,
                }),
            );
            Ok(format!("built \"{name}\" and checked it against the house style. Your person has a \"Would this help?\" card with the preview ({preview}); it is NOT shared with the company until they say yes. Tell them in one sentence what it shows."))
        }
        other => Err(format!("unknown action \"{other}\": use guide, example, build or style")),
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
    if !approve {
        let _ = std::fs::remove_file(d.join("pending.html"));
        return "You said no — the app was not shared.".into();
    }
    let Ok(html) = std::fs::read(d.join("pending.html")) else { return format!("\"{name}\" is already live.") };
    if let Err(e) = write(&d.join("index.html"), &html) {
        return format!("Approved, but the app could not be saved: {e}");
    }
    let _ = std::fs::remove_file(d.join("pending.html"));
    meta["status"] = json!("approved");
    meta["version"] = json!(meta["version"].as_u64().unwrap_or(0) + 1);
    let _ = write(&d.join("meta.json"), meta.to_string().as_bytes());
    let url = format!("/api/company/apps/{slug}/");
    match library.publish_hosted_app(Some(slug), &name, meta["description"].as_str().unwrap_or(""), &url, "", String::new(), vec![], meta["author"].as_str().unwrap_or("ergon"), false) {
        Ok(item) => {
            library.save(root);
            with_suite_lock(|| {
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
            g.replace("const { el, icon, chip, empty, save, mount } = Ergon;", ""),
            g.replace("const { el, icon, chip, empty, save, mount } = Ergon;", "const { el, icon, chip, empty, save } = Ergon;"),
            g.replace("empty(", "nothing("),
        ];
        for (i, c) in cases.iter().enumerate() {
            assert!(!lint(c).is_empty(), "case {i} was not caught");
        }
        // Taking helpers from Ergon in any usual way is fine.
        for pick in ["const { el, icon, chip, empty, save, mount } = Ergon;", "var K = window.Ergon, el = K.el, icon = K.icon, chip = K.chip, empty = K.empty, save = K.save, mount = K.mount;", "function el(){} const { icon, chip, empty, save, mount } = window.Ergon;"] {
            assert!(lint(&g.replace("const { el, icon, chip, empty, save, mount } = Ergon;", pick)).is_empty(), "{pick}");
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
    fn build_stages_then_approval_publishes_and_data_never_overwrites() {
        let root = std::env::temp_dir().join(format!("ergon-appkit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cfg = crate::Config {
            data_dir: root.join("p"),
            workspace_dir: root.join("p/ws"),
            memory_path: root.join("p/memory.md"),
            model_base_url: String::new(),
            model_id: String::new(),
            api_key: None,
        };
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        let args = json!({ "action": "build", "name": "Job board", "description": "Jobs by line", "html": good(), "seed": { "lines": ["A"], "jobs": [] } });
        let out = tool(&cfg, &root, false, "sam", &args).unwrap();
        assert!(out.contains("NOT shared"));
        assert!(page(&root, "job-board", false).is_none() && page(&root, "job-board", true).is_some());
        let d = crate::records::load_decisions(&cfg.data_dir).pop().unwrap();
        let mut lib = Library::default();
        assert!(settle(&root, &cfg.data_dir, &mut lib, &d, true).starts_with("Approved and installed"));
        assert!(page(&root, "job-board", false).is_some());
        assert_eq!(lib.get("job-board").unwrap().url, "/api/company/apps/job-board/");
        assert_eq!(data_put(&root, "job-board", &json!({ "jobs": [1] }), 1), Ok(2));
        assert!(data_put(&root, "job-board", &json!({ "jobs": [2] }), 1).unwrap_err().starts_with("conflict"));
        assert_eq!(data_get(&root, "job-board").unwrap()["data"]["jobs"], json!([1]));
        // In a chat the first build is refused until the person has sent an earlier message.
        let chat = |turns: u64| json!({ "action": "build", "name": "Asked", "html": good(), "seed": {}, "_turns": turns });
        assert!(tool(&cfg, &root, false, "sam", &chat(0)).unwrap_err().starts_with("ask first"));
        assert!(tool(&cfg, &root, false, "sam", &chat(1)).is_ok());
        let bad = json!({ "action": "build", "name": "x", "html": "<p>hi</p>", "seed": {} });
        assert!(tool(&cfg, &root, false, "sam", &bad).unwrap_err().contains("not ready"));
    }
}
