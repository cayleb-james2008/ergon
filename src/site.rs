//! Website edits an agent made go live only after a person says yes. The site is a git folder named
//! `website` in the person's workspace. The agent edits files there; `publish_website` lists what
//! changed on one card. A yes commits and pushes it, then runs the company's deploy connector (for
//! example the Coolify one) so the server picks it up. A no changes nothing online.
//!
//! A change can also be measured. With a `watch` (the daily visit table, the pages changed, the numbers that matter)
//! the same yes covers a test: after the watch days Ergon compares each number with the days before, set against the
//! rest of the site's traffic so a quiet week is not blamed on the page. Clearly worse puts the old page back by itself
//! and tells the person; clearly better is offered for the company playbook (their yes shares it). The model names the
//! table and the pages; Ergon works out every number and makes every call.

use crate::{connectors, growth_engine, measure, proactive_offers, records, Config, Person};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

const VERCEL_API: &str = "https://api.vercel.com";
const MAX_SITE_BYTES: u64 = 200 * 1024 * 1024;

pub const KIND: &str = "site_publish";
const DAY: u64 = 86_400_000;
/// A change smaller than this is not worth acting on, however sure the numbers are.
const MIN_CHANGE: f64 = 0.05;
/// Before and after must be this many standard errors apart, or it is ordinary day-to-day swing.
const SURE: f64 = 2.0;
/// A test whose numbers never arrive is let go this many days after its last day.
const LET_GO_AFTER: u64 = 14;

fn site_dir(cfg: &Config) -> Result<PathBuf, String> {
    let dir = cfg.workspace_dir.join("website");
    let real = dir.symlink_metadata().map_err(|_| "there is no website folder in your files yet".to_string())?;
    if real.file_type().is_symlink() || !dir.join(".git").exists() {
        return Err("the website folder is not a git folder".to_string());
    }
    Ok(dir)
}

fn git(dir: &std::path::Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Ergon", "-c", "user.email=ergon@localhost"])
        .args(args)
        .output()
        .map_err(|e| format!("git is not available: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// The agent asks to publish: one card listing the changed pages. Nothing is pushed here. With a `watch`, the
/// numbers before the change are read now, so a wrong column or page name fails now and not two weeks later.
pub fn request(cfg: &Config, deploy_connector: Option<&str>, watch: &Value, thread_id: &str) -> Result<String, String> {
    let dir = site_dir(cfg)?;
    let changed: Vec<String> = git(&dir, &["status", "--porcelain"])?.lines().map(|l| l[3.min(l.len())..].trim().to_string()).filter(|l| !l.is_empty()).collect();
    if changed.is_empty() {
        return Err("nothing on the website has changed, so there is nothing to publish".to_string());
    }
    let mut steps: Vec<Value> = changed.iter().take(12).enumerate().map(|(i, f)| json!({"id": format!("f{i}"), "text": format!("Changed: {f}"), "later": false})).collect();
    let mut extra = json!({"title": "Publish the website?", "yes": "Publish it", "no": "Not now", "deploy_connector": deploy_connector, "files": changed});
    let mut measured = String::new();
    if !watch.is_null() {
        let (w, before) = start_watch(cfg, watch)?;
        let days = w["days"].as_u64().unwrap_or(14);
        steps.push(json!({"id": "watch", "text": format!("Watching {} on {} for {days} days. Before the change: {before:.1} a day.", w["target"].as_str().unwrap_or(""), names(&w)), "later": false}));
        steps.push(json!({"id": "undo", "text": "If the numbers are clearly worse after that, the old page goes back by itself and you are told. If they are clearly better, you are asked whether to share it with the team.", "later": false}));
        measured = format!(" It will be measured for {days} days and put back if the numbers are clearly worse.");
        extra["watch"] = w;
        extra["before"] = json!(before);
    }
    extra["steps"] = json!(steps);
    // The top line is all most people read, so it says the test too; the detail sits behind "What will happen".
    let also = extra["watch"]["days"].as_u64().map(|d| format!(" and watch the numbers for {d} days")).unwrap_or_default();
    let id = records::add_decision_with(
        &cfg.data_dir,
        KIND,
        &format!("Put {} changed page{} on the live website{also}?", changed.len(), if changed.len() == 1 { "" } else { "s" }),
        None,
        thread_id,
        extra,
    );
    let page = changed.iter().find(|f| f.ends_with(".html")).map(|f| f.trim_matches('"').trim_start_matches("website/").to_string()).unwrap_or_else(|| "index.html".to_string());
    Ok(format!("waiting for your person's yes (decision {id}); nothing is live yet.{measured} Preview link for your summary card: /api/site/preview/{page}"))
}

/// The yes or no on a publish card. `None` for any other decision.
pub fn settle(cfg: &Config, decision: &Value, approve: bool) -> Option<String> {
    if decision["kind"].as_str()? != KIND {
        return None;
    }
    if !approve {
        return Some("You said no. The website was not changed.".to_string());
    }
    let dir = match site_dir(cfg) {
        Ok(d) => d,
        Err(e) => return Some(format!("Approved, but nothing was published: {e}")),
    };
    let has_remote = git(&dir, &["remote"]).is_ok_and(|r| !r.trim().is_empty());
    let sent = git(&dir, &["add", "-A"]).and_then(|_| git(&dir, &["commit", "-m", "Website update approved in Ergon"])).and_then(|_| if has_remote { git(&dir, &["push", "origin", "HEAD"]) } else { Ok(String::new()) });
    if let Err(e) = sent {
        return Some(format!("Approved, but the changes could not be saved: {e}"));
    }
    let sha = git(&dir, &["rev-parse", "HEAD"]).unwrap_or_default().trim().to_string();
    let deploy = decision["deploy_connector"].as_str().filter(|c| !c.is_empty());
    // Only what visitors can reach is measured: a preview or a failed deploy has no visitors.
    let (said, live) = match vercel_config(cfg) {
        Some(conf) => match deploy_vercel(&dir, &conf) {
            Ok(url) if conf.production => (format!("Published. The live site is updating: {url}"), true),
            Ok(url) => (format!("Published as a preview, the live site is untouched: {url}"), false),
            Err(e) => (format!("Approved and saved, but Vercel did not take it: {e}"), false),
        },
        None => match deploy {
            None => ("Published. The changes are in the site's repository.".to_string(), has_remote),
            Some(c) => {
                let out = connectors::settle_delivery_decision(cfg, &json!({"connector_id": c, "payload": {}}));
                (format!("Published. {out}"), out.contains("and delivered"))
            }
        },
    };
    let w = &decision["watch"];
    Some(match (w.is_object(), live) {
        (false, _) => said,
        (true, false) => format!("{said} It is not live, so it is not being measured."),
        (true, true) => match open_test(cfg, decision, &sha, deploy) {
            Ok(day) => format!("{said} Ergon will check the numbers on {day}."),
            Err(e) => format!("{said} It could not be set up for measuring: {e}"),
        },
    })
}

// ---------------------------------------------------------------------------
// Measured changes
// ---------------------------------------------------------------------------

/// What the agent said to watch, checked and tidied. The table is the company's daily visit numbers: one row per
/// page per day, dates written YYYY-MM-DD (shortcut: hourly or differently written dates need a clean-up first).
fn watch_of(w: &Value) -> Result<Value, String> {
    let text = |k: &str| w[k].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).ok_or_else(|| format!("watch needs \"{k}\""));
    let list = |k: &str| -> Vec<String> { w[k].as_array().into_iter().flatten().filter_map(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect() };
    let pages = list("pages");
    if pages.is_empty() {
        return Err("watch needs \"pages\": the pages you changed, written the way the visit table writes them".to_string());
    }
    let mut out = json!({"date": text("date")?, "page": text("page")?, "visits": text("visits")?, "target": text("target")?, "pages": pages, "also": list("also"), "days": w["days"].as_u64().unwrap_or(14).clamp(7, 28), "idea": w["idea"].as_str().unwrap_or("").trim()});
    let mut found = false;
    for k in ["source", "path", "sheet"] {
        if let Some(v) = w[k].as_str().map(str::trim).filter(|v| !v.is_empty()) {
            out[k] = json!(v);
            found |= k != "sheet";
        }
    }
    if !found {
        return Err("watch needs \"path\" (a file) or \"source\" (imported data): where the daily visit numbers are".to_string());
    }
    Ok(out)
}

fn names(w: &Value) -> String {
    w["pages"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
}

/// The number the change is for first, then the ones it must not hurt: the others named, and visits.
fn metrics(w: &Value) -> Vec<String> {
    let mut all = vec![w["target"].as_str().unwrap_or("").to_string()];
    for c in w["also"].as_array().into_iter().flatten().chain(std::iter::once(&w["visits"])).filter_map(Value::as_str) {
        if !all.iter().any(|a| a.eq_ignore_ascii_case(c)) {
            all.push(c.to_string());
        }
    }
    all
}

/// The watch's numbers before the change, or why it cannot be measured. One measured change at a time, because a
/// second would sit in the first one's yardstick.
fn start_watch(cfg: &Config, raw: &Value) -> Result<(Value, f64), String> {
    let w = watch_of(raw)?;
    if vercel_config(cfg).is_some_and(|v| !v.production) {
        return Err("this website's edits go out only as a preview for now, so nobody visits the new page and there is nothing to measure. Ask again without \"watch\".".to_string());
    }
    let root = records::infer_root_data_dir(&cfg.data_dir);
    if let Some(open) = open_tests(&root).first() {
        let site = &open.measure["site"];
        let until = site["shipped_ms"].as_u64().unwrap_or(0) + (site["watch"]["days"].as_u64().unwrap_or(14) + 1) * DAY;
        return Err(format!("the change to {} is still being measured until {}. Wait for its result, or ask again without \"watch\" to publish without measuring.", names(&site["watch"]), records::date_string(until)));
    }
    let role = crate::auth::resolve_person_role(&root, &records::infer_person_id(&cfg.data_dir));
    let from = records::now_millis() - w["days"].as_u64().unwrap_or(14) * DAY;
    let mut before = 0.0;
    for (i, m) in metrics(&w).iter().enumerate() {
        let (_, mean) = window(cfg, &root, role, &w, m, from)?;
        if i == 0 {
            if mean <= 0.0 {
                return Err(format!("{m} on {} was zero in the days before today, so a change cannot be measured against it. Check the page names in the \"{}\" column.", names(&w), w["page"].as_str().unwrap_or("")));
            }
            before = mean;
        }
    }
    Ok((w, before))
}

/// One number over the watch's days from `from_ms`: each day as a share of the rest of the site's visits (a one-page
/// site has no rest, so the day's plain count), and the plain daily average on the changed pages.
fn window(cfg: &Config, root: &Path, role: crate::auth::Role, w: &Value, col: &str, from_ms: u64) -> Result<(Vec<f64>, f64), String> {
    let n = w["days"].as_u64().unwrap_or(14);
    let (from, to) = (records::date_string(from_ms), records::date_string(from_ms + n * DAY));
    let get = |col: &str, on_page: bool| {
        let mut spec = json!({"fn": "sum", "col": col, "per": w["date"], "where": [{"col": w["date"], "op": "gte", "value": from}, {"col": w["date"], "op": "lt", "value": to}]});
        for k in ["source", "path", "sheet"] {
            if !w[k].is_null() {
                spec[k] = w[k].clone();
            }
        }
        measure::per_group(cfg, root, role, &spec, &json!([{"col": w["page"], "op": if on_page { "eq" } else { "ne" }, "value": w["pages"]}]))
    };
    let visits = w["visits"].as_str().unwrap_or("");
    let (mine, rest) = (get(col, true)?, get(visits, false)?);
    let shared = !rest.is_empty();
    let traffic = if shared { rest } else { get(visits, true)? };
    let (mut ratios, mut plain) = (Vec::new(), Vec::new());
    for i in 0..n {
        // How measure writes a date it groups by.
        let key = records::date_string(from_ms + i * DAY).replace('-', "");
        let Some(&t) = traffic.get(&key) else { continue };
        if shared && t <= 0.0 {
            continue;
        }
        let m = mine.get(&key).copied().unwrap_or(0.0);
        plain.push(m);
        ratios.push(if shared { m / t } else { m });
    }
    if (ratios.len() as u64) < n {
        return Err(format!("the visit numbers cover {} of the {n} days from {from} (pages {}, dates need to be written YYYY-MM-DD)", ratios.len(), names(w)));
    }
    Ok((ratios, plain.iter().sum::<f64>() / plain.len() as f64))
}

/// (change as a share of before, whether it is clear): beyond ordinary day-to-day swing and big enough to act on.
fn compare(before: &[f64], after: &[f64]) -> (f64, bool) {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let spread = |v: &[f64], m: f64| v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() as f64 - 1.0) / v.len() as f64;
    let (mb, ma) = (mean(before), mean(after));
    if mb <= 0.0 {
        return (0.0, false);
    }
    let se = (spread(before, mb) + spread(after, ma)).sqrt();
    let change = (ma - mb) / mb;
    (change, (ma - mb).abs() > SURE * se && change.abs() >= MIN_CHANGE)
}

struct Moved {
    name: String,
    /// Plain daily average on the changed pages before, and what it would be after at the same site traffic.
    before: f64,
    after: f64,
    change: f64,
    clear: bool,
}

fn judge(cfg: &Config, root: &Path, role: crate::auth::Role, w: &Value, col: &str, shipped_ms: u64) -> Result<Moved, String> {
    let n = w["days"].as_u64().unwrap_or(14);
    let (ratios_before, before) = window(cfg, root, role, w, col, shipped_ms - n * DAY)?;
    let (ratios_after, _) = window(cfg, root, role, w, col, shipped_ms + DAY)?;
    let (change, clear) = compare(&ratios_before, &ratios_after);
    Ok(Moved { name: col.to_string(), before, after: before * (1.0 + change), change, clear })
}

#[derive(Debug, PartialEq)]
enum Called {
    Won,
    Lost,
    /// The target improved but something it must not hurt got clearly worse.
    Mixed,
    Flat,
}

/// The target first, then the numbers it must not hurt.
fn called(m: &[Moved]) -> Called {
    let hurt = m[1..].iter().any(|g| g.clear && g.change < 0.0);
    match (m[0].clear, m[0].change > 0.0) {
        (true, false) => Called::Lost,
        (true, true) if hurt => Called::Mixed,
        (true, true) => Called::Won,
        _ if hurt => Called::Lost,
        _ => Called::Flat,
    }
}

fn words(m: &Moved) -> String {
    let said = if m.clear { format!("{:+.0}%", m.change * 100.0) } else { "no clear change".to_string() };
    format!("{}: {:.1} a day before, {:.1} now at the same site traffic ({said})", m.name, m.before, m.after)
}

/// Website changes whose days are not judged yet.
fn open_tests(root: &Path) -> Vec<growth_engine::GrowthExperiment> {
    growth_engine::load_experiments(root).into_iter().filter(|e| e.verdict == "running" && e.measure["site"].is_object()).collect()
}

/// A yes on a measured change: start the clock. Returns the day Ergon will look.
fn open_test(cfg: &Config, decision: &Value, sha: &str, deploy: Option<&str>) -> Result<String, String> {
    let w = &decision["watch"];
    let now = records::now_millis();
    let (pages, target) = (names(w), w["target"].as_str().unwrap_or(""));
    let idea = w["idea"].as_str().filter(|i| !i.is_empty()).map(str::to_string).unwrap_or_else(|| format!("Changed {}", decision["files"].as_array().into_iter().flatten().filter_map(Value::as_str).take(4).collect::<Vec<_>>().join(", ")));
    let site = json!({"shipped_ms": now, "sha": sha, "deploy_connector": deploy, "watch": w});
    growth_engine::open_site_test(&records::infer_root_data_dir(&cfg.data_dir), &format!("Website change to {pages}"), &idea, &format!("{target} a day on {pages}"), decision["before"].as_f64().unwrap_or(0.0), site, &records::infer_person_id(&cfg.data_dir))?;
    Ok(records::date_string(now + (w["days"].as_u64().unwrap_or(14) + 1) * DAY))
}

/// Undo the published change with a new commit, send it, and deploy it the way it went out. `Err((retry, why))`:
/// retry means ask again next time (edits waiting in the folder, a send that failed), else a person has to look.
fn put_back(cfg: &Config, site: &Value) -> Result<String, (bool, String)> {
    let dir = site_dir(cfg).map_err(|e| (true, e))?;
    if !git(&dir, &["status", "--porcelain"]).map_err(|e| (true, e))?.trim().is_empty() {
        return Err((true, "the website folder has edits that are not published yet".to_string()));
    }
    let undone = git(&dir, &["revert", "--no-commit", site["sha"].as_str().unwrap_or("")]).and_then(|_| git(&dir, &["commit", "-m", "Website change put back by Ergon: the numbers were clearly worse"]));
    if let Err(e) = undone {
        let _ = git(&dir, &["reset", "--hard", "HEAD"]);
        return Err((false, format!("the page was changed again since, so it cannot go back by itself ({e})")));
    }
    if git(&dir, &["remote"]).is_ok_and(|r| !r.trim().is_empty()) {
        if let Err(e) = git(&dir, &["push", "origin", "HEAD"]) {
            let _ = git(&dir, &["reset", "--hard", "HEAD~1"]);
            return Err((true, format!("the old page could not be sent to the repository: {e}")));
        }
    }
    Ok(match (vercel_config(cfg), site["deploy_connector"].as_str().filter(|c| !c.is_empty())) {
        (Some(v), _) => deploy_vercel(&dir, &v).map_or_else(|e| format!("The old page is saved, but Vercel did not take it: {e}"), |u| format!("The live site is going back: {u}")),
        (None, Some(c)) => connectors::settle_delivery_decision(cfg, &json!({"connector_id": c, "payload": {}})),
        (None, None) => "The old page is back in the site's repository.".to_string(),
    })
}

/// Once a day or so: every measured change whose days are up is judged. Returns how many were closed.
pub fn check_due(root_cfg: &Config, now_ms: u64) -> usize {
    let mut closed = 0;
    for e in open_tests(&root_cfg.data_dir) {
        let site = &e.measure["site"];
        let shipped = site["shipped_ms"].as_u64().unwrap_or(now_ms);
        if now_ms >= shipped + (site["watch"]["days"].as_u64().unwrap_or(14) + 1) * DAY {
            let person = Person { id: e.created_by.clone(), name: String::new(), role: String::new() };
            closed += usize::from(finish(root_cfg, &root_cfg.person_config(&person), &e, now_ms));
        }
    }
    closed
}

/// Judge one test whose days are up. True once it is closed: kept, put back or let go.
fn finish(root_cfg: &Config, cfg: &Config, e: &growth_engine::GrowthExperiment, now_ms: u64) -> bool {
    let root = &root_cfg.data_dir;
    let (site, who) = (&e.measure["site"], &e.created_by);
    let (w, shipped) = (&site["watch"], site["shipped_ms"].as_u64().unwrap_or(now_ms));
    let tell = |title: &str, body: &str, card: &str, id: &str| {
        proactive_offers::emit_notification(&cfg.data_dir, None, who, "site_test", title, body, card, id);
    };
    let close = |after: f64, verdict: &str| {
        let _ = growth_engine::record_experiment_outcome(root, &e.id, after, verdict, Vec::new(), false, who, who);
    };
    let role = crate::auth::resolve_person_role(root, who);
    let pages = names(w);
    let moves: Result<Vec<Moved>, String> = metrics(w).iter().map(|c| judge(cfg, root, role, w, c, shipped)).collect();
    let moves = match moves {
        Ok(m) => m,
        // The numbers can come in late; wait for them, then let the test go.
        Err(_) if now_ms < shipped + (w["days"].as_u64().unwrap_or(14) + 1 + LET_GO_AFTER) * DAY => return false,
        Err(why) => {
            close(e.metric_before, "draft");
            tell("Website change: not measured", &format!("The change to {pages} stays as it is. {why}"), "", "");
            return true;
        }
    };
    let lines = moves.iter().map(words).collect::<Vec<_>>().join("\n");
    let after = moves[0].after;
    // The lift on record is the measured change: from the same days' average, not the one read before the yes.
    let _ = growth_engine::edit_experiment(root, &e.id, |x| x.metric_before = moves[0].before);
    match called(&moves) {
        Called::Won => {
            close(after, "proposed");
            let card = records::add_decision_with(&cfg.data_dir, "growth_winner", &format!("The change to {pages} worked.\n{lines}\nYes adds it to the company playbook."), None, "main", json!({"experiment_id": e.id}));
            tell("Your website change worked", &lines, "decision", &card);
        }
        Called::Lost => match put_back(cfg, site) {
            Ok(done) => {
                close(after, "reverted");
                tell("Put the old page back", &format!("The change to {pages} made things clearly worse.\n{lines}\n{done}"), "", "");
            }
            Err((true, why)) => {
                if site["blocked_told"] != true {
                    tell("The old page is waiting to go back", &format!("The change to {pages} made things clearly worse.\n{lines}\nIt goes back as soon as it can: {why}."), "", "");
                    let _ = growth_engine::edit_experiment(root, &e.id, |x| x.measure["site"]["blocked_told"] = json!(true));
                }
                return false;
            }
            Err((false, why)) => {
                close(after, "draft");
                tell("The old page needs a person to put it back", &format!("The change to {pages} made things clearly worse.\n{lines}\nBut {why}."), "", "");
            }
        },
        Called::Mixed => {
            close(after, "draft");
            tell("Website change: mixed result, kept", &format!("{} improved but something else got clearly worse. It is still live; ask your agent to put the old page back if you prefer.\n{lines}", moves[0].name), "", "");
        }
        Called::Flat => {
            close(after, "draft");
            tell("Website change: no clear difference", &format!("The change to {pages} stays. Nothing moved beyond ordinary day-to-day swing.\n{lines}"), "", "");
        }
    }
    true
}

/// Where the site lives on Vercel. Set in `company/site.json`; the token is the vault secret `vercel_token`.
/// Edits go out as a preview unless `production` is true, so the live site only changes when a company chooses so.
pub struct Vercel {
    pub project: String,
    pub team: String,
    pub production: bool,
    pub api: String,
    token: String,
}

pub fn vercel_config(cfg: &Config) -> Option<Vercel> {
    let v: Value = serde_json::from_slice(&std::fs::read(cfg.data_dir.join("company/site.json")).ok()?).ok()?;
    let project = v["vercel_project"].as_str().filter(|p| !p.is_empty())?.to_string();
    let token = crate::secret_store::get_secret(&cfg.data_dir, "vercel_token").ok().flatten().filter(|t| !t.is_empty())?;
    Some(Vercel {
        project,
        team: v["vercel_team"].as_str().unwrap_or("").to_string(),
        production: v["production"] == true,
        api: v["api"].as_str().unwrap_or(VERCEL_API).trim_end_matches('/').to_string(),
        token,
    })
}

fn site_files(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), String> {
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        let t = e.file_type().map_err(|e| e.to_string())?;
        if t.is_symlink() || name == ".git" || name == "node_modules" {
            continue;
        }
        if t.is_dir() {
            site_files(&p, base, out)?;
        } else {
            out.push((p.strip_prefix(base).map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/"), p));
        }
    }
    Ok(())
}

fn sha1_hex(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

/// Uploads every file, then asks Vercel for a deployment of exactly that folder. Returns the deployment's address.
pub fn deploy_vercel(dir: &std::path::Path, v: &Vercel) -> Result<String, String> {
    let mut files = Vec::new();
    site_files(dir, dir, &mut files)?;
    let mut total = 0u64;
    let mut listed = Vec::new();
    let team = if v.team.is_empty() { String::new() } else { format!("teamId={}", v.team) };
    for (name, path) in &files {
        let bytes = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
        total += bytes.len() as u64;
        if total > MAX_SITE_BYTES {
            return Err("the site is larger than 200 MB".to_string());
        }
        let sha = sha1_hex(&bytes);
        ureq::post(&format!("{}/v2/files?{team}", v.api))
            .set("Authorization", &format!("Bearer {}", v.token))
            .set("x-vercel-digest", &sha)
            .set("Content-Type", "application/octet-stream")
            .send_bytes(&bytes)
            .map_err(|e| format!("could not upload {name}: {e}"))?;
        listed.push(json!({"file": name, "sha": sha, "size": bytes.len()}));
    }
    let mut body = json!({"name": v.project, "project": v.project, "files": listed, "projectSettings": {"framework": null}});
    if v.production {
        body["target"] = json!("production");
    }
    let r: Value = ureq::post(&format!("{}/v13/deployments?skipAutoDetectionConfirmation=1&{team}", v.api))
        .set("Authorization", &format!("Bearer {}", v.token))
        .send_json(body)
        .map_err(|e| format!("could not create the deployment: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    r["url"].as_str().map(|u| format!("https://{u}")).ok_or_else(|| "Vercel did not say where the deployment is".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn moved(change: f64, clear: bool) -> Moved {
        Moved { name: "n".into(), before: 10.0, after: 10.0 * (1.0 + change), change, clear }
    }

    #[test]
    fn only_a_change_beyond_ordinary_swing_and_worth_acting_on_is_clear() {
        let steady = [100.0, 104.0, 96.0, 102.0, 98.0, 101.0, 99.0];
        let (up, clear) = compare(&steady, &steady.map(|x| x * 1.3));
        assert!(clear && (up - 0.3).abs() < 1e-9);
        // Sure but small: 2% on steady numbers is not worth acting on.
        assert!(!compare(&steady, &steady.map(|x| x * 1.02)).1);
        // Big but within the swing: wild days make 30% mean nothing.
        let wild = [10.0, 190.0, 40.0, 160.0, 70.0, 130.0, 100.0];
        assert!(!compare(&wild, &wild.map(|x| x * 1.3)).1);
        // No starting number, no verdict.
        assert_eq!(compare(&[0.0; 7], &[5.0; 7]), (0.0, false));
    }

    #[test]
    fn the_target_decides_and_the_others_can_only_veto() {
        let (down, flat) = (moved(-0.4, true), moved(0.01, false));
        assert_eq!(called(&[moved(0.4, true), moved(0.0, false)]), Called::Won);
        assert_eq!(called(&[moved(0.4, true), moved(-0.2, true)]), Called::Mixed);
        assert_eq!(called(&[down, moved(0.0, false)]), Called::Lost);
        assert_eq!(called(&[flat, moved(-0.2, true)]), Called::Lost, "a flat target that costs visits is worse");
        assert_eq!(called(&[moved(0.01, false), moved(0.3, true)]), Called::Flat, "a rise elsewhere is not the target's win");
    }

    /// A stand-in Vercel that records each request line and body size, and answers like the real one.
    fn stub() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let mut buf = Vec::new();
                let mut chunk = [0u8; 8192];
                loop {
                    let n = s.read(&mut chunk).unwrap_or(0);
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(h) = text.find("\r\n\r\n") {
                        let len = text[..h].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if buf.len() >= h + 4 + len {
                            log.lock().unwrap().push(text);
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                let body = r#"{"url":"bakery-concept-abc.vercel.app"}"#;
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (addr, seen)
    }

    #[test]
    fn a_site_goes_to_vercel_as_a_preview_unless_the_company_says_production() {
        let dir = std::env::temp_dir().join(format!("ergon-site-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), "<h1>Hi</h1>").unwrap();
        std::fs::write(dir.join("assets/a.txt"), "a").unwrap();
        let (api, seen) = stub();
        let mut v = Vercel { project: "bakery-concept".into(), team: "team_x".into(), production: false, api, token: "t".into() };
        let url = deploy_vercel(&dir, &v).unwrap();
        assert_eq!(url, "https://bakery-concept-abc.vercel.app");
        let log = seen.lock().unwrap().clone();
        assert_eq!(log.iter().filter(|r| r.starts_with("POST /v2/files?teamId=team_x")).count(), 2);
        let dep = log.iter().find(|r| r.starts_with("POST /v13/deployments")).unwrap();
        assert!(dep.contains("\"index.html\"") && dep.contains("\"assets/a.txt\"") && !dep.contains("production"));
        v.production = true;
        deploy_vercel(&dir, &v).unwrap();
        assert!(seen.lock().unwrap().iter().filter(|r| r.starts_with("POST /v13/deployments")).last().unwrap().contains("production"));
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    /// Real Vercel, preview only. Run by hand: ERGON_VERCEL_TOKEN_FILE=<file holding the token> ERGON_VERCEL_PROJECT=bakery-concept
    /// ERGON_VERCEL_TEAM=<team id> ERGON_SITE_DIR=<folder> cargo test --lib real_vercel_preview -- --ignored --nocapture
    #[test]
    #[ignore]
    fn real_vercel_preview() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let token = std::fs::read_to_string(env("ERGON_VERCEL_TOKEN_FILE")).unwrap().trim().to_string();
        let v = Vercel { project: env("ERGON_VERCEL_PROJECT"), team: env("ERGON_VERCEL_TEAM"), production: false, api: VERCEL_API.into(), token };
        let url = deploy_vercel(std::path::Path::new(&env("ERGON_SITE_DIR")), &v).unwrap();
        println!("PREVIEW {url}");
    }
}
