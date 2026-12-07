//! Competitor watch: the growth loop's eyes on the market. A company names its competitors and the public
//! pages worth watching (prices, services, offers, reviews, jobs). Each check reads those pages, compares
//! every one with the copy kept from the last visit and reports only what changed. No model is involved, so
//! a quiet week costs nothing; the agent reads the changes, works out where the company can do better and
//! sends concrete ideas to `growth_engine::run_batch`. Public pages only: no sign-ins, no forms.
//!
//! State is in `company/competitors.json` (who, and which pages) and `company/competitor_pages/` (the last
//! visit to each page), so every employee's agent sees the same watch.

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::{date_string, now_millis};
use crate::tools::atomic_write_bytes_with_mode;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_COMPETITORS: usize = 15;
const MAX_PAGES: usize = 5;
/// Kept per page. shortcut: 200 characters a line and 400 lines a page, so a long page is watched from the top; upgrade if a site hides what matters lower down.
const LINE_CHARS: usize = 200;
const PAGE_LINES: usize = 400;
/// Lines shown per side of one page, and characters in one report, so the answer fits what the agent reads.
const SHOWN: usize = 10;
const REPORT_CHARS: usize = 5000;
/// A page with fewer lines than this builds itself in a browser (or blocked the visit): the watch cannot see it.
const MIN_LINES: usize = 2;
/// A line shorter than this is a stray mark, not content.
const MIN_CHARS: usize = 3;

static LOCK: Mutex<()> = Mutex::new(());

fn list_path(root: &Path) -> PathBuf {
    crate::company_db::company_dir(root).join("competitors.json")
}

fn page_path(root: &Path, url: &str) -> PathBuf {
    crate::company_db::company_dir(root).join("competitor_pages").join(format!("{}.json", &crate::tripwire::sha256_hex(url.as_bytes())[..16]))
}

fn load(root: &Path) -> Vec<Value> {
    std::fs::read_to_string(list_path(root))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["competitors"].as_array().cloned())
        .unwrap_or_default()
}

fn save(root: &Path, all: &[Value]) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(&json!({ "competitors": all })).map_err(|e| e.to_string())?;
    atomic_write_bytes_with_mode(&list_path(root), &bytes, Some(0o600)).map_err(|e| format!("could not save the competitor list: {e}"))
}

/// The last visit to a page: when, and its lines.
fn load_page(root: &Path, url: &str) -> Option<(u64, Vec<String>)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(page_path(root, url)).ok()?).ok()?;
    let lines = v["lines"].as_array()?.iter().filter_map(|l| l.as_str().map(str::to_string)).collect();
    Some((v["looked_ms"].as_u64().unwrap_or(0), lines))
}

fn save_page(root: &Path, url: &str, lines: &[String]) -> Result<(), String> {
    let bytes = serde_json::to_vec(&json!({ "url": url, "looked_ms": now_millis(), "lines": lines })).map_err(|e| e.to_string())?;
    atomic_write_bytes_with_mode(&page_path(root, url), &bytes, Some(0o600)).map_err(|e| format!("could not keep the copy of {url}: {e}"))
}

fn same_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Start watching a competitor, or add pages to one already watched.
pub fn add(root: &Path, name: &str, urls: &[String], note: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || contains_secret_pattern(name) || contains_host_path(name) || name.chars().count() > 80 {
        return Err("give the competitor's name (a short plain name, no keys or file paths)".to_string());
    }
    let note = note.trim();
    if contains_secret_pattern(note) || contains_host_path(note) {
        return Err("refused the note: it looks like a secret or a file path".to_string());
    }
    let mut pages = Vec::new();
    for u in urls.iter().map(|u| u.trim()) {
        let web = u.starts_with("http://") || u.starts_with("https://");
        if !web || u.chars().count() > 300 || u.contains(char::is_whitespace) || contains_secret_pattern(u) {
            return Err(format!("not a public web address the watch can read: {u}"));
        }
        if !pages.iter().any(|p: &String| p == u) {
            pages.push(u.to_string());
        }
    }
    if pages.is_empty() {
        return Err("give at least one public page to watch (https://...): prices, services, offers, reviews or jobs".to_string());
    }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(root);
    let at = match all.iter().position(|c| same_name(c["name"].as_str().unwrap_or(""), name)) {
        Some(i) => i,
        None if all.len() >= MAX_COMPETITORS => return Err(format!("{MAX_COMPETITORS} competitors are already watched: remove one first")),
        None => {
            all.push(json!({ "name": name, "note": note, "pages": [], "added_ms": now_millis() }));
            all.len() - 1
        }
    };
    let mut have: Vec<String> = all[at]["pages"].as_array().map(|a| a.iter().filter_map(|p| p.as_str().map(str::to_string)).collect()).unwrap_or_default();
    for p in pages {
        if !have.contains(&p) {
            have.push(p);
        }
    }
    if have.len() > MAX_PAGES {
        return Err(format!("{name} already has pages watched; at most {MAX_PAGES} pages for one competitor, so pick the ones that matter most"));
    }
    all[at]["pages"] = json!(have);
    if !note.is_empty() {
        all[at]["note"] = json!(note);
    }
    save(root, &all)?;
    let more = if have.len() == 1 { " Only one page is watched, and a home page rarely shows prices, services or offers: read the site (fetch_url; its menu and /sitemap.xml name the pages) and add the pricing, services, offers and reviews pages too." } else { "" };
    Ok(format!("Watching {name}: {} page(s). The first check keeps a copy; changes show from the next one.{more}", have.len()))
}

/// Stop watching a competitor and forget what was kept of its pages.
pub fn remove(root: &Path, name: &str) -> Result<String, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = load(root);
    let Some(at) = all.iter().position(|c| same_name(c["name"].as_str().unwrap_or(""), name)) else {
        return Err(format!("no competitor named {name} is watched"));
    };
    let gone = all.remove(at);
    let kept: HashSet<&str> = all.iter().flat_map(|c| c["pages"].as_array().into_iter().flatten().filter_map(Value::as_str)).collect();
    for u in gone["pages"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|u| !kept.contains(u)) {
        let _ = std::fs::remove_file(page_path(root, u));
    }
    save(root, &all)?;
    Ok(format!("Stopped watching {}.", gone["name"].as_str().unwrap_or(name)))
}

/// Who is watched, which pages, and when each was last looked at.
pub fn list(root: &Path) -> String {
    let all = load(root);
    if all.is_empty() {
        return "No competitors are watched yet. Ask who the company's competitors are, then add_competitor with their name and the public pages worth watching (prices, services, offers, reviews, jobs).".to_string();
    }
    let mut out = vec![format!("Watching {} competitor(s):", all.len())];
    for c in &all {
        let note = c["note"].as_str().filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default();
        out.push(format!("- {}{note}", c["name"].as_str().unwrap_or("")));
        for u in c["pages"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let seen = load_page(root, u).map_or("not looked at yet".to_string(), |(ms, _)| format!("last looked at {}", date_string(ms)));
            out.push(format!("  {u} — {seen}"));
        }
    }
    out.join("\n")
}

/// A line that quotes a price or a discount, which is what a competitor's move usually is.
/// shortcut: a currency sign before a digit, or "% off"; upgrade if prices are written other ways ("USD 120").
fn is_price(line: &str) -> bool {
    let cs: Vec<char> = line.chars().collect();
    cs.windows(2).any(|w| matches!(w[0], '$' | '€' | '£') && w[1].is_ascii_digit()) || line.to_lowercase().contains("% off")
}

/// What a visit sees, made comparable: short lines, no empties or repeats, a bounded page.
fn tidy(lines: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    lines
        .into_iter()
        .map(|l| l.chars().take(LINE_CHARS).collect::<String>())
        .filter(|l| l.chars().count() >= MIN_CHARS && l.chars().any(char::is_alphanumeric) && seen.insert(l.clone()))
        .take(PAGE_LINES)
        .collect()
}

/// `+`/`-` lines for one side of a change, prices first.
fn show(sign: char, lines: &[&String], out: &mut Vec<String>) {
    let (prices, rest): (Vec<&String>, Vec<&String>) = lines.iter().copied().partition(|l| is_price(l));
    for l in prices.iter().chain(rest.iter()).take(SHOWN) {
        out.push(format!("  {sign} {}{l}", if is_price(l) { "[price] " } else { "" }));
    }
    if lines.len() > SHOWN {
        out.push(format!("  {sign} …and {} more", lines.len() - SHOWN));
    }
}

/// Visit the watched pages (all, or one competitor's) and say what changed since last time.
/// Pages are read one after another on the calling thread, so the running agent's egress rules
/// (blocked addresses, injected-text lockdown) apply to every visit. shortcut: sequential; upgrade past ~40 pages.
pub fn check(root: &Path, only: Option<&str>, fetch: &dyn Fn(&str) -> Result<Vec<String>, String>) -> Result<String, String> {
    let all = load(root);
    if all.is_empty() {
        return Ok(list(root));
    }
    let mut targets = Vec::new();
    for c in all.iter().filter(|c| only.is_none_or(|o| same_name(c["name"].as_str().unwrap_or(""), o))) {
        for u in c["pages"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            targets.push((c["name"].as_str().unwrap_or("").to_string(), u.to_string()));
        }
    }
    if targets.is_empty() {
        return Err(format!("no competitor named {} is watched", only.unwrap_or("")));
    }

    let (mut same, mut first, mut changed, mut bad) = (0, 0, Vec::new(), Vec::new());
    for (name, url) in &targets {
        let seen = load_page(root, url).map(|(_, l)| l);
        let lines = match fetch(url) {
            Ok(l) => tidy(l),
            Err(e) => {
                bad.push(format!("{name}: {url} could not be read ({e})"));
                continue;
            }
        };
        if lines.len() < MIN_LINES {
            let why = if seen.as_ref().is_some_and(|s| s.len() >= MIN_LINES) { "now shows almost nothing: blocked or down?" } else { "shows almost no text to a plain page read, so the watch cannot see changes on it; watch another page of theirs" };
            bad.push(format!("{name}: {url} {why}"));
            continue;
        }
        save_page(root, url, &lines)?;
        let Some(old) = seen else {
            first += 1;
            continue;
        };
        let (was, now): (HashSet<&String>, HashSet<&String>) = (old.iter().collect(), lines.iter().collect());
        let added: Vec<&String> = lines.iter().filter(|l| !was.contains(l)).collect();
        let gone: Vec<&String> = old.iter().filter(|l| !now.contains(l)).collect();
        if added.is_empty() && gone.is_empty() {
            same += 1;
            continue;
        }
        let mut block = vec![format!("{name}: {url} ({} new, {} gone)", added.len(), gone.len())];
        if lines.len() >= 10 && added.len() * 10 > lines.len() * 6 {
            block.push("  note: most of this page is new, so it may be a redesign or rotating content; read the details with care".to_string());
        }
        show('+', &added, &mut block);
        show('-', &gone, &mut block);
        changed.push(block.join("\n"));
    }

    let mut out = vec![format!(
        "Looked at {} page(s): {} changed, {same} the same, {first} seen for the first time (copy kept, changes show from the next check), {} could not be read.",
        targets.len(),
        changed.len(),
        bad.len()
    )];
    let mut size = out[0].len();
    for (i, block) in changed.iter().enumerate() {
        if size + block.len() > REPORT_CHARS {
            out.push(format!("…and {} more changed page(s): ask again with a competitor's name to read them.", changed.len() - i));
            break;
        }
        size += block.len();
        out.push(block.clone());
    }
    out.extend(bad);
    Ok(out.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn root(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("ergon-competitors-{}-{label}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(crate::company_db::company_dir(&p)).unwrap();
        p
    }

    fn pages(items: &[(&str, &[&str])]) -> RefCell<HashMap<String, Vec<String>>> {
        RefCell::new(items.iter().map(|(u, l)| (u.to_string(), l.iter().map(|s| s.to_string()).collect())).collect())
    }

    fn run(root: &Path, only: Option<&str>, web: &RefCell<HashMap<String, Vec<String>>>) -> String {
        check(root, only, &|u| web.borrow().get(u).cloned().ok_or_else(|| "404".to_string())).unwrap()
    }

    const A: &str = "https://birch.example/pricing";
    const B: &str = "https://cedar.example/services";

    #[test]
    fn a_change_shows_once_prices_first_and_a_quiet_week_says_so() {
        let root = root("change");
        add(&root, "Birch Supply", &[A.to_string()], "main rival").unwrap();
        add(&root, "Cedar & Co", &[B.to_string()], "").unwrap();
        let web = pages(&[
            (A, &["Install from $120 per room", "Free design visit", "Contact us today"]),
            (B, &["Commercial flooring", "Residential flooring", "Call for a quote"]),
        ]);
        let first = run(&root, None, &web);
        assert!(first.contains("2 seen for the first time") && !first.contains("[price]"), "{first}");
        assert!(run(&root, None, &web).contains("2 the same"));

        web.borrow_mut().insert(A.to_string(), ["Install from $95 per room", "Free quote within 24 hours", "Free design visit", "Contact us today"].map(String::from).to_vec());
        let report = run(&root, None, &web);
        assert!(report.contains("1 changed, 1 the same"), "{report}");
        let (new_at, old_at) = (report.find("+ [price] Install from $95").unwrap(), report.find("- [price] Install from $120").unwrap());
        assert!(new_at < report.find("+ Free quote within 24 hours").unwrap() && new_at < old_at, "{report}");
        assert!(!report.contains("Free design visit"), "unchanged lines stay out: {report}");
        assert!(run(&root, None, &web).contains("2 the same"), "the new copy is what the next check compares with");
        assert!(list(&root).contains("Birch Supply (main rival)") && list(&root).contains("last looked at"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unreadable_and_blank_pages_keep_the_good_copy_and_say_so() {
        let root = root("unreadable");
        add(&root, "Birch Supply", &[A.to_string(), B.to_string()], "").unwrap();
        let web = pages(&[(A, &["Install from $120 per room", "Free design visit", "Contact us today"]), (B, &["Residential flooring", "Commercial flooring", "Call for a quote"])]);
        run(&root, None, &web);
        web.borrow_mut().remove(A);
        web.borrow_mut().insert(B.to_string(), vec!["Access denied".to_string()]);
        let report = run(&root, None, &web);
        assert!(report.contains("0 changed") && report.contains("2 could not be read"), "{report}");
        assert!(report.contains("404") && report.contains("blocked or down"), "{report}");
        web.borrow_mut().insert(A.to_string(), ["Install from $120 per room", "Free design visit", "Contact us today"].map(String::from).to_vec());
        web.borrow_mut().insert(B.to_string(), ["Residential flooring", "Commercial flooring", "Call for a quote"].map(String::from).to_vec());
        assert!(run(&root, None, &web).contains("2 the same"), "a bad visit must not replace the good copy");

        // A page that never shows text is called out, not silently watched.
        add(&root, "Spa", &["https://spa.example/app".to_string()], "").unwrap();
        web.borrow_mut().insert("https://spa.example/app".to_string(), vec!["Loading".to_string()]);
        assert!(run(&root, Some("spa"), &web).contains("cannot see changes on it"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_long_change_is_cut_to_what_fits_and_says_how_much_more() {
        let root = root("long");
        add(&root, "Birch Supply", &[A.to_string()], "").unwrap();
        let old: Vec<String> = (0..30).map(|i| format!("Old line number {i}")).collect();
        let web = RefCell::new(HashMap::from([(A.to_string(), old)]));
        run(&root, None, &web);
        web.borrow_mut().insert(A.to_string(), (0..30).map(|i| format!("Fresh line number {i}")).collect());
        let report = run(&root, None, &web);
        assert!(report.contains("30 new, 30 gone") && report.contains("…and 20 more") && report.contains("most of this page is new"), "{report}");
        assert!(report.len() < REPORT_CHARS + 200);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_list_is_bounded_checked_and_can_be_emptied() {
        let root = root("list");
        assert!(list(&root).contains("No competitors are watched yet"));
        assert!(check(&root, None, &|_| Ok(vec![])).unwrap().contains("add_competitor"));
        assert!(add(&root, "", &[A.to_string()], "").is_err());
        assert!(add(&root, "Birch", &[], "").is_err());
        assert!(add(&root, "Birch", &["ftp://x.example/a".to_string()], "").is_err());
        assert!(add(&root, "Birch", &["https://x.example/?key=sk-abcdefghijklmnopqrstuvwxyz123456".to_string()], "").is_err());
        assert!(add(&root, "Birch", &[A.to_string()], "see /home/cayleb/notes").is_err());
        assert!(add(&root, "Birch", &[A.to_string()], "").unwrap().contains("Only one page is watched"));
        assert!(!add(&root, "birch", &[A.to_string(), B.to_string()], "").unwrap().contains("Only one page"));
        assert_eq!(load(&root).len(), 1, "the same name adds pages instead of a second competitor");
        let many: Vec<String> = (0..MAX_PAGES).map(|i| format!("https://birch.example/p{i}")).collect();
        assert!(add(&root, "Birch", &many, "").is_err());
        assert!(check(&root, Some("nobody"), &|_| Ok(vec![])).is_err());
        let web = pages(&[(A, &["Install from $120 per room", "Free design visit", "Contact us today"])]);
        run(&root, Some("Birch"), &web);
        assert!(page_path(&root, A).exists());
        add(&root, "Twin", &[A.to_string()], "").unwrap();
        remove(&root, "BIRCH").unwrap();
        assert!(page_path(&root, A).exists(), "another competitor still watches that page");
        remove(&root, "twin").unwrap();
        assert!(!page_path(&root, A).exists() && remove(&root, "Birch").is_err());
        for i in 0..MAX_COMPETITORS {
            add(&root, &format!("Rival {i}"), &[A.to_string()], "").unwrap();
        }
        assert!(add(&root, "One too many", &[A.to_string()], "").is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
