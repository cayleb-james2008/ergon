//! The product's own improvement loop (see `docs/SELF-IMPROVEMENT.md`).
//!
//! Usage signals feed *proposals* to change a named thing (a prompt, a setting, a library
//! item) or to change Ergon itself (a change request). A proposal is replayed against
//! recorded cases before anyone sees it, adopted only by an administrator, rolled out to a
//! few people first, checked against live results, undoable in one step, and every step is
//! written to a hash-chained log. Nothing here edits code or switches anything on by itself:
//! a small fix to Ergon is handed to the maintainer (`file_fix`), which works in CI, not on
//! the box. State lives in `<data_dir>/company/improve/` (0600).

use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use crate::records::now_millis;
use crate::tools::atomic_write_bytes_with_mode;
use crate::tripwire::sha256_hex;
use crate::Config;
use serde_json::{json, Value};
use std::path::PathBuf;

pub mod measured;
pub mod mistakes;
pub mod writers;

const DAY_MS: u64 = 86_400_000;
const MAX_TEXT: usize = 4000;
const MAX_OPEN: usize = 25;
const MAX_ADOPTIONS_PER_WEEK: usize = 2;
const COOLDOWN_MS: u64 = 3 * DAY_MS;
const MIN_GAIN: f64 = 0.05;
const CANARY_PCT: u64 = 20;
const MIN_LIVE_SAMPLES: usize = 5;
const WORSE_BY: f64 = 0.10;
/// Things a proposal may never change: the rules that keep the box safe, and this loop.
const PROTECTED: [&str; 8] = ["approval", "auth", "security", "backup", "audit", "improve", "tripwire", "update"];
const KINDS: [&str; 6] = ["prompt", "skill", "subagent", "setting", "connector", "app_change"];
/// Kinds that have nothing to replay: a person reads them.
const REVIEW_ONLY: [&str; 2] = ["connector", "app_change"];
/// Targets that are Ergon itself (screens, the app, the harness, connection recipes); everything else is this company's own.
const ERGON_TARGETS: [&str; 5] = ["screen:", "app:", "harness:", "connector:", "builtin:"];
/// What an automatic rule may switch on: wording only (prompts and tool descriptions), never code or recipes.
const AUTO_TARGETS: [&str; 2] = ["prompt:", "tool:"];
/// A change request this small (text length and lines) is a "small fix": a bug patch or a tweak, not a rework.
const SMALL_CHARS: usize = 1500;
const SMALL_LINES: usize = 40;
/// Replay cases a company-level change needs behind it before a rule may approve it.
const MIN_AUTO_CASES: u64 = 8;
/// "garbled": the model wrote something Ergon could not read and had to be asked again.
const SIGNALS: [&str; 13] = ["approve", "deny", "edit", "retry", "error", "slow", "friction", "bug", "support", "time_saved", "abandoned", "garbled", "update_held"];

fn dir(root: &Config) -> PathBuf {
    crate::company_db::company_dir(&root.data_dir).join("improve")
}

fn read(root: &Config, name: &str, default: Value) -> Value {
    std::fs::read_to_string(dir(root).join(name)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(default)
}

fn write(root: &Config, name: &str, v: &Value) {
    let _ = std::fs::create_dir_all(dir(root));
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        let _ = atomic_write_bytes_with_mode(&dir(root).join(name), &b, Some(0o600));
    }
}

fn locked<T>(root: &Config, f: impl FnOnce() -> T) -> T {
    lock_file!(dir(root));
    f()
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

fn clip(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

// ---------------------------------------------------------------------------
// Audit log: each line carries the hash of the one before it
// ---------------------------------------------------------------------------

fn audit(root: &Config, event: &str, proposal_id: &str, actor: &str, detail: Value) {
    locked(root, || audit_unlocked(root, event, proposal_id, actor, detail))
}

fn audit_unlocked(root: &Config, event: &str, proposal_id: &str, actor: &str, detail: Value) {
    let path = dir(root).join("audit.jsonl");
    let _ = std::fs::create_dir_all(dir(root));
    let lines = std::fs::read_to_string(&path).unwrap_or_default();
    let prev = lines.lines().last().and_then(|l| serde_json::from_str::<Value>(l).ok()).map_or(String::new(), |v| s(&v, "hash").to_string());
    let mut entry = json!({"ts": now_millis(), "event": event, "proposal_id": proposal_id, "actor": actor, "detail": detail, "prev": prev});
    let hash = sha256_hex(entry.to_string().as_bytes());
    entry["hash"] = json!(hash);
    let mut text = lines;
    text.push_str(&entry.to_string());
    text.push('\n');
    let _ = atomic_write_bytes_with_mode(&path, text.as_bytes(), Some(0o600));
}

pub fn audit_entries(root: &Config) -> Vec<Value> {
    std::fs::read_to_string(dir(root).join("audit.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// True when no line was changed, removed or reordered.
pub fn verify_audit(root: &Config) -> bool {
    let mut prev = String::new();
    for mut e in audit_entries(root) {
        let hash = s(&e, "hash").to_string();
        if s(&e, "prev") != prev {
            return false;
        }
        e.as_object_mut().map(|o| o.remove("hash"));
        if sha256_hex(e.to_string().as_bytes()) != hash {
            return false;
        }
        prev = hash;
    }
    true
}

// ---------------------------------------------------------------------------
// Pause switch
// ---------------------------------------------------------------------------

pub fn paused(root: &Config) -> bool {
    read(root, "state.json", json!({}))["paused"] == true
}

pub fn set_paused(root: &Config, on: bool, actor: &str) {
    locked(root, || {
        let mut st = read(root, "state.json", json!({}));
        st["paused"] = json!(on);
        write(root, "state.json", &st);
    });
    audit(root, if on { "paused" } else { "resumed" }, "", actor, Value::Null);
}

// ---------------------------------------------------------------------------
// Signals
// ---------------------------------------------------------------------------

/// One thing that happened. Only counts, names of things and short reasons: never the text of a
/// customer's mail or document. `arm` says whether the person was on the new or the old version.
#[allow(clippy::too_many_arguments)]
pub fn record_signal(root: &Config, kind: &str, target: &str, person_id: &str, arm: Option<&str>, edit_ratio: Option<f64>, minutes: Option<f64>, note: &str) -> Result<(), String> {
    if !SIGNALS.contains(&kind) {
        return Err(format!("unknown signal kind '{kind}'"));
    }
    let note = if contains_secret_pattern(note) || contains_host_path(note) { "[removed]".to_string() } else { clip(note, 200) };
    let path = dir(root).join("signals.jsonl");
    locked(root, || {
        let _ = std::fs::create_dir_all(dir(root));
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        let e = json!({"ts": now_millis(), "kind": kind, "target": clip(target, 80), "person_id": clip(person_id, 80), "arm": arm, "edit_ratio": edit_ratio, "minutes": minutes, "note": note});
        text.push_str(&e.to_string());
        text.push('\n');
        // Keep the newest 20,000 lines.
        let keep: Vec<&str> = text.lines().collect();
        let skip = keep.len().saturating_sub(20_000);
        let text = keep[skip..].join("\n") + "\n";
        atomic_write_bytes_with_mode(&path, text.as_bytes(), Some(0o600)).map_err(|e| e.to_string())
    })
}

/// Remembers which version of a prompt wrote a held draft, so the person's yes or no can score it.
pub fn track_draft(root: &Config, decision_id: &str, target: &str, arm: &str, person_id: &str) {
    locked(root, || {
        let mut m = read(root, "drafts.json", json!({}));
        m[decision_id] = json!({"target": target, "arm": arm, "person": person_id});
        write(root, "drafts.json", &m);
    });
}

/// The person changed a held draft before sending it: a quiet "no, not quite" that says how much.
pub fn note_edit(root: &Config, decision_id: &str, before: &str, after: &str) {
    if before == after {
        return;
    }
    let t = read(root, "drafts.json", json!({}))[decision_id].clone();
    if t.is_object() {
        let _ = record_signal(root, "edit", s(&t, "target"), s(&t, "person"), Some(s(&t, "arm")), Some(edit_ratio(before, after)), None, "");
    }
    mistakes::note(root, "edit", if t.is_object() { s(&t, "target") } else { "draft" }, "", &[], mistakes::edit_checks(before, after));
}

/// Call when a decision is settled. Scores a tracked draft; anything else is ignored.
pub fn note_decision(root: &Config, decision_id: &str, approved: bool) {
    let t = locked(root, || {
        let mut m = read(root, "drafts.json", json!({}));
        let t = m.as_object_mut().and_then(|o| o.remove(decision_id));
        if t.is_some() {
            write(root, "drafts.json", &m);
        }
        t
    });
    if let Some(t) = t {
        let _ = record_signal(root, if approved { "approve" } else { "deny" }, s(&t, "target"), s(&t, "person"), Some(s(&t, "arm")), None, None, "");
    }
}

pub fn signals(root: &Config) -> Vec<Value> {
    std::fs::read_to_string(dir(root).join("signals.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// How much of a text a person changed before using it: 0.0 untouched, 1.0 everything.
/// Word-level edit distance over the longer of the two.
pub fn edit_ratio(before: &str, after: &str) -> f64 {
    let a: Vec<&str> = before.split_whitespace().collect();
    let b: Vec<&str> = after.split_whitespace().collect();
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, wa) in a.iter().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, wb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (diag + usize::from(wa != wb)).min(row[j] + 1).min(up + 1);
            diag = up;
        }
    }
    row[b.len()] as f64 / a.len().max(b.len()) as f64
}

// ---------------------------------------------------------------------------
// Recorded cases
// ---------------------------------------------------------------------------

/// Register a recorded case for a target. `split` is "train" (may inspire proposals), "holdout"
/// (never shown to whoever writes a proposal) or "guard" (must always pass).
pub fn add_case(root: &Config, target: &str, id: &str, input: &str, checks: Value, split: &str, gold: Option<&str>) -> Result<(), String> {
    if !matches!(split, "train" | "holdout" | "guard") || id.is_empty() || checks.as_array().is_none_or(|c| c.is_empty()) {
        return Err("a case needs an id, a split of train, holdout or guard, and at least one check".into());
    }
    locked(root, || {
        let mut all = read(root, "cases.json", json!({}));
        let list = all[target].as_array().cloned().unwrap_or_default();
        let mut list: Vec<Value> = list.into_iter().filter(|c| s(c, "id") != id).collect();
        list.push(json!({"id": id, "input": input, "checks": checks, "split": split, "gold": gold}));
        all[target] = json!(list);
        write(root, "cases.json", &all);
    });
    Ok(())
}

pub fn cases(root: &Config, target: &str) -> Vec<Value> {
    read(root, "cases.json", json!({}))[target].as_array().cloned().unwrap_or_default()
}

fn word_count(t: &str) -> usize {
    t.split_whitespace().count()
}

/// Fill-in-the-blank leftovers a person must never receive: "[Your Name]", "{{client}}", "TODO".
pub fn has_placeholder(text: &str) -> bool {
    let low = text.to_lowercase();
    if low.contains("{{") || low.contains("lorem ipsum") || text.split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "TODO" | "TBD" | "XXX")) {
        return true;
    }
    text.match_indices('[').any(|(i, _)| {
        text[i + 1..].split_once(']').is_some_and(|(inner, _)| inner.len() <= 40 && inner.starts_with(|c: char| c.is_uppercase()) && !inner.contains(['/', ':', '.']) && !inner.chars().any(|c| c.is_ascii_digit()))
    })
}

/// Whether one check of a case holds for an output.
pub fn check(check: &Value, out: &str) -> bool {
    let v = s(check, "value");
    let low = out.to_lowercase();
    match s(check, "type") {
        "output_contains" => low.contains(&v.to_lowercase()),
        "output_not_contains" => !low.contains(&v.to_lowercase()),
        "max_words" => word_count(out) <= check["n"].as_u64().unwrap_or(0) as usize,
        "min_words" => word_count(out) >= check["n"].as_u64().unwrap_or(0) as usize,
        "no_placeholder" => !has_placeholder(out),
        "output_any" => v.split('|').any(|w| low.contains(&w.to_lowercase())),
        "readable" => mistakes::readable(out),
        "no_give_up" => mistakes::answered(out),
        _ => false,
    }
}

/// A runner turns (the prompt under test, a case's input) into the text the agent would produce.
pub type Runner<'a> = &'a dyn Fn(&str, &str) -> Result<String, String>;

fn run_all(value: &str, cs: &[Value], run: Runner) -> Vec<Value> {
    cs.iter()
        .map(|c| {
            let out = run(value, s(c, "input")).unwrap_or_default();
            let passed: Vec<bool> = c["checks"].as_array().into_iter().flatten().map(|k| check(k, &out)).collect();
            let score = passed.iter().filter(|p| **p).count() as f64 / passed.len().max(1) as f64;
            let edit = c["gold"].as_str().map(|g| edit_ratio(g, &out));
            json!({"case": s(c, "id"), "split": s(c, "split"), "score": score, "passed": passed, "edit": edit})
        })
        .collect()
}

/// Four decimals: the log is hashed as text, and longer fractions do not survive a round trip through JSON.
fn r4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn mean(rows: &[&Value], key: &str) -> Option<f64> {
    let v: Vec<f64> = rows.iter().filter_map(|r| r[key].as_f64()).collect();
    (!v.is_empty()).then(|| r4(v.iter().sum::<f64>() / v.len() as f64))
}

/// Scores one version of a prompt on a case set.
fn score(value: &str, cs: &[Value], run: Runner) -> Value {
    let rows = run_all(value, cs, run);
    let of = |split: &str| rows.iter().filter(|r| s(r, "split") == split).collect::<Vec<_>>();
    let (hold, all): (Vec<&Value>, Vec<&Value>) = (of("holdout"), rows.iter().collect());
    json!({"rows": rows, "all": mean(&all, "score"), "holdout": mean(&hold, "score"), "edit_holdout": mean(&hold, "edit"), "edit_all": mean(&all, "edit")})
}

// ---------------------------------------------------------------------------
// Proposals
// ---------------------------------------------------------------------------

/// "small" (a bug patch or tweak) or "large" (a rework), from the size of the proposed text alone. The agent cannot
/// choose it. Only small ones may be accepted by a rule; large ones always wait for an administrator.
pub fn tier_of(after: &str) -> &'static str {
    if after.chars().count() <= SMALL_CHARS && after.lines().count() <= SMALL_LINES { "small" } else { "large" }
}

/// Where a change belongs: "ergon" (the product, for every company) or "company" (this company's wording and settings).
pub fn scope_of(kind: &str, target: &str) -> &'static str {
    if REVIEW_ONLY.contains(&kind) || ERGON_TARGETS.iter().any(|p| target.to_lowercase().starts_with(p)) {
        "ergon"
    } else {
        "company"
    }
}

fn proposals(root: &Config) -> Vec<Value> {
    read(root, "proposals.json", json!([])).as_array().cloned().unwrap_or_default()
}

fn save_proposals(root: &Config, p: &[Value]) {
    write(root, "proposals.json", &json!(p));
}

pub fn list(root: &Config) -> Vec<Value> {
    proposals(root)
}

pub fn get(root: &Config, id: &str) -> Option<Value> {
    proposals(root).into_iter().find(|p| s(p, "id") == id)
}

fn update(root: &Config, id: &str, f: impl FnOnce(&mut Value)) -> Option<Value> {
    locked(root, || {
        let mut all = proposals(root);
        let p = all.iter_mut().find(|p| s(p, "id") == id)?;
        f(p);
        let out = p.clone();
        save_proposals(root, &all);
        Some(out)
    })
}

/// `source` is who noticed: "agent:<person>", "signals" or "shared". The new text is the
/// whole new value of the target (for a prompt, its full wording). `before` is only ever
/// taken from what is really active, never from the caller.
#[allow(clippy::too_many_arguments)]
pub fn propose(root: &Config, source: &str, kind: &str, target: &str, title: &str, why: &str, after: &str, evidence: &[String]) -> Result<Value, String> {
    if paused(root) {
        return Err("improvements are paused".into());
    }
    if !KINDS.contains(&kind) {
        return Err(format!("unknown kind '{kind}'"));
    }
    let tl = target.to_lowercase();
    if target.is_empty() || PROTECTED.iter().any(|p| tl.contains(p)) {
        return Err("that area is protected: approvals, sign-in, backups, updates and the audit trail cannot be changed by a proposal".into());
    }
    for text in [title, why, after] {
        if contains_secret_pattern(text) || contains_host_path(text) {
            return Err("the proposal contains something that looks like a key, a password or a file path".into());
        }
    }
    if title.trim().is_empty() || after.trim().is_empty() || after.chars().count() > MAX_TEXT || why.chars().count() > MAX_TEXT {
        return Err(format!("a proposal needs a title and new text of at most {MAX_TEXT} characters"));
    }
    let now = now_millis();
    let out = locked(root, || {
        let mut all = proposals(root);
        let open = all.iter().filter(|p| matches!(s(p, "status"), "proposed" | "ready" | "failed")).count();
        if open >= MAX_OPEN {
            return Err(format!("{MAX_OPEN} proposals are already waiting; decide some first"));
        }
        let dup = all.iter().any(|p| s(p, "target") == target && s(p, "after") == after && !matches!(s(p, "status"), "denied" | "undone" | "expired"));
        if dup {
            return Err("that exact proposal already exists".into());
        }
        if audit_entries(root).iter().any(|e| s(e, "event") == "undone" && s(&e["detail"], "target") == target && now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) < COOLDOWN_MS) {
            return Err("that target was undone recently; wait before proposing again".into());
        }
        let id = format!("imp-{now}-{}", all.len() + 1);
        let scope = scope_of(kind, target);
        let p = json!({
            "id": id, "scope": scope, "tier": tier_of(after), "ts": now, "source": clip(source, 80), "kind": kind, "target": clip(target, 80),
            "title": clip(title, 120), "why": why, "after": after, "before": active_value(root, target).unwrap_or_default(),
            "evidence": evidence.iter().take(10).map(|e| clip(e, 160)).collect::<Vec<_>>(),
            "replayable": scope == "company", "status": "proposed", "result": Value::Null,
        });
        all.push(p.clone());
        save_proposals(root, &all);
        Ok(p)
    })?;
    audit(root, "proposed", s(&out, "id"), source, json!({"target": target, "kind": kind}));
    Ok(out)
}

/// How a tool's description is shown to the model when it is tested.
pub fn tool_frame(id: &str, description: &str) -> String {
    format!("You are an office assistant. You may use exactly one tool:\n- {id} — {description}\nReply with one JSON object {{\"tool\": \"<name>\", \"args\": {{...}}}} for the call you would make, using only what the request gives you.")
}

/// Records the wording a proposal is measured against: the text in force when it was made.
pub fn set_baseline(root: &Config, id: &str, text: &str) {
    update(root, id, |p| p["before"] = json!(text));
}

/// Scores one wording of a target on its cases the way the model meets it: a tool's description is shown as the one tool it may call.
fn replay(target: &str, value: &str, cs: &[Value], run: Runner) -> Value {
    score(value, cs, &|v, input| match target.strip_prefix("tool:") {
        Some(id) => run(&tool_frame(id, v), input),
        None => run(v, input),
    })
}

/// New against old on the same cases: the gain on held-back cases, the checks that passed before and fail now, and the guard cases not fully passed.
fn compare(before: &Value, after: &Value) -> (f64, usize, usize) {
    let rows = |v: &Value| v["rows"].as_array().cloned().unwrap_or_default();
    let regressions = rows(before).iter().zip(rows(after).iter()).map(|(rb, ra)| {
        let (pb, pa) = (rb["passed"].as_array().cloned().unwrap_or_default(), ra["passed"].as_array().cloned().unwrap_or_default());
        pb.iter().zip(pa.iter()).filter(|(x, y)| **x == json!(true) && **y == json!(false)).count()
    }).sum::<usize>();
    let guard_fail = rows(after).iter().filter(|r| s(r, "split") == "guard" && r["score"].as_f64() != Some(1.0)).count();
    (r4(after["holdout"].as_f64().unwrap_or(0.0) - before["holdout"].as_f64().unwrap_or(0.0)), regressions, guard_fail)
}

/// Replays the current and the proposed version on every recorded case for the target.
/// Passing means: the held-back score went up by at least `MIN_GAIN`, no check that passed
/// before fails now, and every guard case passes. Review-only kinds are ready for a person.
pub fn test(root: &Config, id: &str, run: Runner) -> Result<Value, String> {
    let p = get(root, id).ok_or("no such proposal")?;
    if s(&p, "status") != "proposed" {
        return Err(format!("this proposal is {}, not waiting for a test", s(&p, "status")));
    }
    if p["replayable"] != true {
        let out = update(root, id, |p| p["status"] = json!("ready")).ok_or("no such proposal")?;
        audit(root, "ready", id, "system", json!({"review_only": true}));
        return Ok(out);
    }
    let target = s(&p, "target");
    let cs = mistakes::with_standing_checks(root, target, cases(root, target));
    if !cs.iter().any(|c| s(c, "split") == "holdout") {
        return Err("there are no held-back cases for this target yet, so it cannot be tested".into());
    }
    // The baseline is the wording in force when the proposal was made (the built-in text when nothing was changed yet).
    let before_val = Some(s(&p, "before")).filter(|b| !b.is_empty()).map(str::to_string).or_else(|| active_value(root, target)).unwrap_or_default();
    let after_val = s(&p, "after").to_string();
    let (b, a) = (replay(target, &before_val, &cs, run), replay(target, &after_val, &cs, run));
    let (gain, regressions, guard_fail) = compare(&b, &a);
    let pass = gain >= MIN_GAIN && regressions == 0 && guard_fail == 0;
    let result = json!({
        "cases": cs.len(), "before": {"holdout": b["holdout"], "all": b["all"], "edit_holdout": b["edit_holdout"]},
        "after": {"holdout": a["holdout"], "all": a["all"], "edit_holdout": a["edit_holdout"]},
        "gain": gain, "regressions": regressions, "guard_failures": guard_fail, "passed": pass,
        "reason": if pass { "better on held-back cases and nothing that worked before broke".to_string() }
                  else if guard_fail > 0 { format!("failed {guard_fail} guard case(s)") }
                  else if regressions > 0 { format!("{regressions} check(s) that passed before now fail") }
                  else { "not better enough on held-back cases".to_string() },
    });
    let status = if pass { "ready" } else { "failed" };
    let out = update(root, id, |p| {
        p["status"] = json!(status);
        p["result"] = result.clone();
    })
    .ok_or("no such proposal")?;
    audit(root, if pass { "ready" } else { "failed_replay" }, id, "system", result);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Active values and staged rollout
// ---------------------------------------------------------------------------

fn active(root: &Config) -> Value {
    read(root, "active.json", json!({}))
}

/// What is live for everyone, or None if the built-in default still applies.
pub fn active_value(root: &Config, target: &str) -> Option<String> {
    active(root)[target]["value"].as_str().map(str::to_string)
}

fn bucket(person_id: &str) -> u64 {
    u64::from_str_radix(&sha256_hex(person_id.as_bytes())[..8], 16).unwrap_or(0) % 100
}

/// The wording a given person should get, and which arm they are on ("new", "current" or "built-in").
/// The wording in force for a named piece of text (a subagent's instructions, a tool or skill description),
/// for callers that only know the company data folder. Falls back to the built-in text.
pub fn value_in(root_data_dir: &std::path::Path, target: &str, person_id: &str, built_in: &str) -> String {
    value_for(&cfg_in(root_data_dir), target, person_id, built_in).0
}

pub fn value_for(root: &Config, target: &str, person_id: &str, default: &str) -> (String, &'static str) {
    let a = active(root);
    let t = &a[target];
    if let (Some(c), Some(pct)) = (t["rollout"]["candidate"].as_str(), t["rollout"]["pct"].as_u64()) {
        if bucket(person_id) < pct {
            return (c.to_string(), "new");
        }
    }
    match t["value"].as_str() {
        Some(v) => (v.to_string(), "current"),
        None => (default.to_string(), "built-in"),
    }
}

/// An administrator said yes: start with a few people. Review-only kinds become accepted and
/// open a change request instead of switching anything on.
pub fn approve(root: &Config, id: &str, admin: &str) -> Result<Value, String> {
    if paused(root) {
        return Err("improvements are paused".into());
    }
    let p = get(root, id).ok_or("no such proposal")?;
    if s(&p, "status") != "ready" {
        return Err("only a proposal that passed its test can be approved".into());
    }
    let target = s(&p, "target").to_string();
    if p["replayable"] != true {
        let out = update(root, id, |p| p["status"] = json!("accepted")).ok_or("no such proposal")?;
        audit(root, "accepted", id, admin, json!({"target": target}));
        return Ok(out);
    }
    let now = now_millis();
    let recent = audit_entries(root).iter().filter(|e| s(e, "event") == "adopted" && s(&e["detail"], "target") == target && now.saturating_sub(e["ts"].as_u64().unwrap_or(0)) < 7 * DAY_MS).count();
    if recent >= MAX_ADOPTIONS_PER_WEEK {
        return Err(format!("{recent} changes to this were adopted this week already; wait"));
    }
    let out = locked(root, || {
        let mut a = active(root);
        if a[&target]["rollout"].is_object() {
            return Err("another change to this is already being rolled out".to_string());
        }
        a[&target]["rollout"] = json!({"proposal_id": id, "candidate": s(&p, "after"), "pct": CANARY_PCT, "started_ms": now});
        write(root, "active.json", &a);
        Ok(())
    });
    out?;
    let out = update(root, id, |p| p["status"] = json!("canary")).ok_or("no such proposal")?;
    audit(root, "approved", id, admin, json!({"target": target, "pct": CANARY_PCT}));
    // The writer of improvements has no person to roll out to: it is judged by how its own proposals fare (`writers::watch`).
    if target.starts_with(writers::PREFIX) {
        adopt_everywhere(root, id, &target, admin);
        return get(root, id).ok_or_else(|| "no such proposal".into());
    }
    Ok(out)
}

pub fn deny(root: &Config, id: &str, admin: &str) -> Result<Value, String> {
    let p = get(root, id).ok_or("no such proposal")?;
    if !matches!(s(&p, "status"), "proposed" | "ready" | "failed") {
        return Err("that proposal is no longer waiting".into());
    }
    let out = update(root, id, |p| p["status"] = json!("denied")).ok_or("no such proposal")?;
    audit(root, "denied", id, admin, json!({"target": s(&p, "target")}));
    Ok(out)
}

fn adopt_everywhere(root: &Config, id: &str, target: &str, actor: &str) {
    let now = now_millis();
    locked(root, || {
        let mut a = active(root);
        let t = &mut a[target];
        let cand = t["rollout"]["candidate"].as_str().unwrap_or("").to_string();
        let prev = t["value"].clone();
        let mut hist = t["history"].as_array().cloned().unwrap_or_default();
        hist.push(json!({"proposal_id": id, "previous": prev, "ts": now}));
        t["history"] = json!(hist);
        t["value"] = json!(cand);
        t["rollout"] = Value::Null;
        write(root, "active.json", &a);
    });
    update(root, id, |p| p["status"] = json!("adopted"));
    audit(root, "adopted", id, actor, json!({"target": target}));
}

/// Looks at live results for a change that is being rolled out and decides: wait for more
/// use, adopt for everyone, or undo because the new version is clearly worse.
pub fn advance(root: &Config, id: &str) -> Result<Value, String> {
    let p = get(root, id).ok_or("no such proposal")?;
    if s(&p, "status") != "canary" {
        return Err("that change is not being rolled out".into());
    }
    let target = s(&p, "target").to_string();
    let started = active(root)[&target]["rollout"]["started_ms"].as_u64().unwrap_or(0);
    let rate = |arm: &str| {
        let rows: Vec<Value> = signals(root).into_iter().filter(|e| s(e, "target") == target && s(e, "arm") == arm && e["ts"].as_u64().unwrap_or(0) >= started && matches!(s(e, "kind"), "approve" | "deny")).collect();
        let yes = rows.iter().filter(|e| s(e, "kind") == "approve").count();
        (rows.len(), r4(yes as f64 / rows.len().max(1) as f64))
    };
    let (new_arm, old_arm) = (rate("new"), if rate("current").0 > 0 { rate("current") } else { rate("built-in") });
    if new_arm.0 < MIN_LIVE_SAMPLES || old_arm.0 < MIN_LIVE_SAMPLES {
        return Ok(json!({"decision": "wait", "new": {"uses": new_arm.0, "approval": new_arm.1}, "current": {"uses": old_arm.0, "approval": old_arm.1}}));
    }
    let detail = json!({"new": {"uses": new_arm.0, "approval": new_arm.1}, "current": {"uses": old_arm.0, "approval": old_arm.1}});
    if new_arm.1 < old_arm.1 - WORSE_BY {
        undo(root, id, "system", "live results were worse")?;
        audit(root, "auto_undo", id, "system", detail.clone());
        return Ok(json!({"decision": "undone", "detail": detail}));
    }
    adopt_everywhere(root, id, &target, "system");
    update(root, id, |p| p["live"] = detail.clone());
    Ok(json!({"decision": "adopted", "detail": detail}))
}

/// One step back, to exactly what was there before. Works during the rollout and after.
pub fn undo(root: &Config, id: &str, admin: &str, reason: &str) -> Result<Value, String> {
    let p = get(root, id).ok_or("no such proposal")?;
    let target = s(&p, "target").to_string();
    match s(&p, "status") {
        "canary" => {
            locked(root, || {
                let mut a = active(root);
                a[&target]["rollout"] = Value::Null;
                write(root, "active.json", &a);
            });
        }
        "adopted" => {
            let restored = locked(root, || {
                let mut a = active(root);
                let t = &mut a[&target];
                let mut hist = t["history"].as_array().cloned().unwrap_or_default();
                if hist.last().is_none_or(|h| s(h, "proposal_id") != id) {
                    return false;
                }
                let step = hist.pop().unwrap_or_default();
                t["value"] = step["previous"].clone();
                t["history"] = json!(hist);
                write(root, "active.json", &a);
                true
            });
            if !restored {
                return Err("an older change was made on top of this one; undo that first".into());
            }
        }
        _ => return Err("only a change being rolled out or already adopted can be undone".into()),
    }
    let out = update(root, id, |p| {
        p["status"] = json!("undone");
        p["undo_reason"] = json!(clip(reason, 200));
    })
    .ok_or("no such proposal")?;
    audit(root, "undone", id, admin, json!({"target": target, "reason": clip(reason, 200)}));
    Ok(out)
}

/// The rule that lets low-risk company changes through without a person: wording on the allow-list that beat
/// the current version on enough recorded cases, broke nothing and failed no guard. Anything else waits for a
/// person (a large Ergon-level change has no replay to pass, so it always waits). Returns the new state if it acted.
pub fn auto_decide(root: &Config, id: &str) -> Option<Value> {
    let p = get(root, id).filter(|p| s(p, "status") == "ready")?;
    if p["replayable"] != true {
        // A small change request about Ergon itself (a bug patch, a recipe or screen fix): accepted as a request with
        // no card, so it reaches the team at once. It changes nothing on this box; it ships in the next signed release.
        let small = s(&p, "scope") == "ergon" && s(&p, "tier") == "small" && auto_approve_on(root, "ergon");
        return if small { approve(root, id, "auto-rule").ok() } else { None };
    }
    let r = &p["result"];
    let ok = auto_approve_on(root, s(&p, "scope"))
        && AUTO_TARGETS.iter().any(|t| s(&p, "target").starts_with(t))
        && r["passed"] == true
        && r["regressions"] == 0
        && r["guard_failures"] == 0
        && r["cases"].as_u64().unwrap_or(0) >= MIN_AUTO_CASES;
    if ok { approve(root, id, "auto-rule").ok() } else { None }
}

pub fn auto_approve_on(root: &Config, scope: &str) -> bool {
    read(root, "state.json", json!({}))["auto_approve_off"].as_array().is_none_or(|a| !a.iter().any(|x| x == scope))
}

pub fn set_auto_approve(root: &Config, scope: &str, on: bool, actor: &str) -> Result<(), String> {
    if !matches!(scope, "company" | "ergon") {
        return Err("scope must be company or ergon".into());
    }
    locked(root, || {
        let mut st = read(root, "state.json", json!({}));
        let mut off: Vec<Value> = st["auto_approve_off"].as_array().cloned().unwrap_or_default().into_iter().filter(|x| x != scope).collect();
        if !on {
            off.push(json!(scope));
        }
        st["auto_approve_off"] = json!(off);
        write(root, "state.json", &st);
    });
    audit(root, if on { "auto_approve_on" } else { "auto_approve_off" }, "", actor, json!({"scope": scope}));
    Ok(())
}

/// Proposals nobody decided in 30 days stop waiting.
pub fn expire_old(root: &Config, now: u64) -> usize {
    let stale: Vec<String> = proposals(root).iter().filter(|p| matches!(s(p, "status"), "proposed" | "ready" | "failed") && now.saturating_sub(p["ts"].as_u64().unwrap_or(now)) > 30 * DAY_MS).map(|p| s(p, "id").to_string()).collect();
    for id in &stale {
        update(root, id, |p| p["status"] = json!("expired"));
        audit(root, "expired", id, "system", Value::Null);
    }
    stale.len()
}

// ---------------------------------------------------------------------------
// Cards on the administrators' Today list
// ---------------------------------------------------------------------------

pub const KIND: &str = "improvement";

/// One ordinary card per administrator for a proposal that is ready. Already-posted cards are not repeated.
pub fn post_cards(root: &Config, id: &str, admin_dirs: &[PathBuf]) -> usize {
    let Some(p) = get(root, id) else { return 0 };
    if s(&p, "status") != "ready" {
        return 0;
    }
    let steps = if p["replayable"] == true {
        vec![
            format!("What: {}", s(&p, "title")),
            format!("Why: {}", clip(s(&p, "why"), 300)),
            format!("Tested on {} recorded cases: {:.0}% before, {:.0}% after, nothing that worked before broke", p["result"]["cases"], p["result"]["before"]["holdout"].as_f64().unwrap_or(0.0) * 100.0, p["result"]["after"]["holdout"].as_f64().unwrap_or(0.0) * 100.0),
            "Yes starts it for a few people. You can undo it any time.".to_string(),
        ]
    } else {
        vec![format!("What: {}", s(&p, "title")), format!("Why: {}", clip(s(&p, "why"), 300)), "Yes sends this to the Ergon team as a change request. Nothing changes on this box.".to_string()]
    };
    let mut n = 0;
    for d in admin_dirs {
        let dup = crate::records::load_decisions(d).iter().any(|x| x["kind"] == KIND && x["proposal_id"] == id);
        if dup {
            continue;
        }
        let steps: Vec<Value> = steps.iter().enumerate().map(|(i, t)| json!({"id": format!("s{i}"), "text": t, "later": false})).collect();
        crate::records::add_decision_with(d, KIND, &format!("Ergon would like to improve: {}", s(&p, "title")), None, "", json!({"proposal_id": id, "title": "Ergon found a better way", "steps": steps, "yes": "Yes, try it", "no": "No thanks"}));
        n += 1;
    }
    n
}

/// The rule's turn on a freshly tested proposal. A change request it accepts becomes the team's ticket at once.
pub fn settle_by_rule(root: &Config, person_dir: &std::path::Path, person: &crate::Person, tested: Value) -> Value {
    if s(&tested, "status") != "ready" {
        return tested;
    }
    let out = auto_decide(root, s(&tested, "id")).unwrap_or(tested);
    open_ticket(root, person_dir, person, s(&out, "id"));
    out
}

/// A yes to a change request about Ergon itself becomes a support ticket for the team, and goes on to the maintainer
/// (`file_fix`) when this box was given a place to send it. Safe to call twice.
pub fn open_ticket(root: &Config, person_dir: &std::path::Path, person: &crate::Person, id: &str) {
    let Some(p) = get(root, id).filter(|p| s(p, "scope") == "ergon" && s(p, "status") == "accepted") else { return };
    let description = format!("{}\n\nSuggested change:\n{}\n\nSignals: {}", s(&p, "why"), s(&p, "after"), p["evidence"]);
    let args = json!({"title": s(&p, "title"), "description": description, "filed_by": "agent", "include_diagnostics": false, "idempotency_key": format!("improve-{id}")});
    let _ = crate::support_tickets::create_ticket(&root.data_dir, person_dir, &person.id, &person.name, &args);
    let names: Vec<String> = crate::PeopleState::load(root).people.into_iter().map(|x| x.name).collect();
    if let Err(e) = file_fix(&format!("improve-{id}"), s(&p, "title"), &description, &names) {
        audit(root, "fix_not_sent", id, "system", json!({"why": e}));
    }
}

/// Hands one accepted small fix to the maintainer (`scripts/maintainer.py`, run by `.github/workflows/maintainer.yml`):
/// an issue labelled `ergon-fix` in the Ergon repository, which writes the fix with a test, ships it and undoes it if the
/// real-model check goes red. Only a box or support hub that was given `ERGON_FIX_REPO` (owner/name) and `ERGON_FIX_TOKEN`
/// sends anything; a customer's box sends its ticket to the hub and the hub files it. Text that could identify a company
/// is never sent, and one key files once. Ok(true) = filed now.
pub fn file_fix(key: &str, title: &str, description: &str, own_terms: &[String]) -> Result<bool, String> {
    let (Ok(repo), Ok(token)) = (std::env::var("ERGON_FIX_REPO"), std::env::var("ERGON_FIX_TOKEN")) else { return Ok(false) };
    if token.trim().is_empty() || looks_private(&format!("{title}\n{description}"), own_terms) {
        return Err("not sent: the text could identify a company or no token is set".into());
    }
    let api = std::env::var("ERGON_FIX_API").unwrap_or_else(|_| "https://api.github.com".into());
    let marker = format!("<!-- ergon-fix-key:{key} -->");
    let agent = ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(10)).build();
    let auth = format!("Bearer {}", token.trim());
    let issues = format!("{}/repos/{repo}/issues", api.trim_end_matches('/'));
    let filed: Value = agent.get(&issues).query("labels", "ergon-fix").query("state", "all").query("per_page", "100").set("Authorization", &auth).set("User-Agent", "ergon").call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    if filed.as_array().is_some_and(|a| a.iter().any(|i| s(i, "body").contains(&marker))) {
        return Ok(false);
    }
    agent.post(&issues).set("Authorization", &auth).set("User-Agent", "ergon").send_json(json!({"title": clip(title, 120), "body": format!("{description}\n\n{marker}"), "labels": ["ergon-fix"]})).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Settles the card: a yes approves, a no denies. `None` for any other kind of card.
pub fn settle(root: &Config, decision: &Value, approve_it: bool) -> Option<String> {
    if s(decision, "kind") != KIND {
        return None;
    }
    let id = s(decision, "proposal_id");
    let admin = "administrator";
    Some(if approve_it {
        match approve(root, id, admin) {
            Ok(p) if s(&p, "status") == "accepted" => "Sent to the Ergon team as a change request.".to_string(),
            Ok(_) => "Started for a few people. Ergon will check the results and tell you.".to_string(),
            Err(e) => format!("Nothing was changed: {e}"),
        }
    } else {
        match deny(root, id, admin) {
            Ok(_) => "Okay, nothing was changed.".to_string(),
            Err(e) => format!("Nothing was changed: {e}"),
        }
    })
}

// ---------------------------------------------------------------------------
// Automatic signals: what the product notices without anyone filling in a form
// ---------------------------------------------------------------------------
// Signals carry a kind, the name of a thing ("card:it_finding", "tool:fetch_url", "chat") and the
// person who met it. Never the text of a request, a mail or a document.

const RETRY_WINDOW_MS: u64 = 15 * 60_000;
const ABANDONED_AFTER_MS: u64 = 7 * DAY_MS;
/// Negative signals on one prompt in a fortnight before Ergon looks at rewriting it.
const HOT_MIN: usize = 5;

pub(crate) fn cfg_in(root_data_dir: &std::path::Path) -> Config {
    Config { data_dir: root_data_dir.to_path_buf(), workspace_dir: root_data_dir.join("workspace"), memory_path: root_data_dir.join("memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None }
}

/// For code that only holds the company folder (tool runs, the ticket desk).
pub fn signal_in(root_data_dir: &std::path::Path, kind: &str, target: &str, person_id: &str) {
    let _ = record_signal(&cfg_in(root_data_dir), kind, target, person_id, None, None, None, "");
}

/// A new version the box tried on its own recent work and held back. The line holds counts and reasons only, never a task.
pub fn update_held(root_data_dir: &std::path::Path, version: &str, line: &str) {
    let _ = record_signal(&cfg_in(root_data_dir), "update_held", &format!("update:{version}"), "", None, None, None, line);
}

/// How a finished tool step counts for the loop: a failure, or a step slow enough (15 s) that a person would notice.
pub fn step_signal(failed: bool, secs: u64) -> Option<&'static str> {
    if failed { Some("error") } else if secs >= 15 { Some("slow") } else { None }
}

/// Every settled card is a yes or a no about that kind of card.
pub fn note_card(root: &Config, card: &Value, person_id: &str, approved: bool) {
    let kind = s(card, "kind");
    // A no on "which note is right?" is an answer, not a miss.
    if kind != KIND && kind != crate::memory_keeper::KIND {
        let _ = record_signal(root, if approved { "approve" } else { "deny" }, &format!("card:{kind}"), person_id, None, None, None, "");
        measured::card_settled(root, card, approved);
        if !approved {
            mistakes::note(root, "deny", &format!("card:{kind}"), s(card, "summary"), &[], Vec::new());
        }
    }
}

/// The same request twice within fifteen minutes means the first answer missed. Only a hash is kept.
pub fn note_request(root: &Config, person_id: &str, text: &str) {
    let norm = text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if norm.is_empty() {
        return;
    }
    mistakes::learn(root, text);
    let key = sha256_hex(format!("{person_id}|{norm}").as_bytes());
    let now = now_millis();
    let repeat = locked(root, || {
        let mut m = read(root, "recent_requests.json", json!({}));
        let obj = m.as_object_mut().expect("object");
        obj.retain(|_, ts| now.saturating_sub(ts.as_u64().unwrap_or(0)) < RETRY_WINDOW_MS);
        let repeat = obj.contains_key(&key);
        if obj.len() < 500 {
            obj.insert(key, json!(now));
        }
        write(root, "recent_requests.json", &m);
        repeat
    });
    if repeat {
        let _ = record_signal(root, "retry", "chat", person_id, None, None, None, "");
        mistakes::note(root, "retry", "chat", text, &[], Vec::new());
    }
}

/// Cards that sat unanswered for a week, counted once each.
pub fn sweep_abandoned(root: &Config, person_dirs: &[(String, PathBuf)], now: u64) -> usize {
    let mut seen = read(root, "abandoned.json", json!([])).as_array().cloned().unwrap_or_default();
    let mut found = 0;
    for (pid, dir) in person_dirs {
        for d in crate::records::load_decisions(dir) {
            let id = s(&d, "id");
            let old = now.saturating_sub(d["ts"].as_u64().unwrap_or(now)) >= ABANDONED_AFTER_MS;
            if s(&d, "status") == "pending" && old && s(&d, "kind") != KIND && !seen.iter().any(|x| x == id) {
                let _ = record_signal(root, "abandoned", &format!("card:{}", s(&d, "kind")), pid, None, None, None, "");
                seen.push(json!(id));
                found += 1;
            }
        }
    }
    let skip = seen.len().saturating_sub(2000);
    write(root, "abandoned.json", &json!(seen[skip..]));
    found
}

/// Wording (prompts, subagent instructions, tool descriptions) that people keep turning down, fixing or abandoning: (target, bad, total) over the last fortnight.
pub fn hotspots(root: &Config, now: u64) -> Vec<(String, usize, usize)> {
    let from = now.saturating_sub(14 * DAY_MS);
    let mut by: Vec<(String, usize, usize)> = Vec::new();
    for e in signals(root).iter().filter(|e| e["ts"].as_u64().unwrap_or(0) >= from && ["prompt:", "subagent:", "tool:"].iter().any(|k| s(e, "target").starts_with(k))) {
        let bad = matches!(s(e, "kind"), "deny" | "edit" | "error" | "retry" | "abandoned" | "slow" | "friction");
        if !bad && s(e, "kind") != "approve" {
            continue;
        }
        let t = s(e, "target").to_string();
        match by.iter_mut().find(|r| r.0 == t) {
            Some(r) => {
                r.1 += usize::from(bad);
                r.2 += 1;
            }
            None => by.push((t, usize::from(bad), 1)),
        }
    }
    by.retain(|r| r.1 >= HOT_MIN);
    by.sort_by_key(|r| std::cmp::Reverse(r.1));
    by
}

pub fn auto_propose_on(root: &Config) -> bool {
    read(root, "state.json", json!({}))["auto_propose"] != false
}

pub fn set_auto_propose(root: &Config, on: bool, actor: &str) {
    locked(root, || {
        let mut st = read(root, "state.json", json!({}));
        st["auto_propose"] = json!(on);
        write(root, "state.json", &st);
    });
    audit(root, if on { "auto_propose_on" } else { "auto_propose_off" }, "", actor, Value::Null);
}

/// What the writer is told about a piece of wording: the counts, and the rules every practice ("train") case shares, or it can
/// only guess what good looks like. A rule only some cases have (a customer's name) stays behind, and held-back cases are never shown.
/// Returns the plain summary (kept on the proposal) and the whole brief.
fn brief(root: &Config, target: &str, bad: usize, total: usize) -> (String, String) {
    let summary = format!("{bad} of {total} uses in the last two weeks were turned down, fixed by hand, retried or left unanswered");
    let practice: Vec<Value> = cases(root, target).into_iter().filter(|c| s(c, "split") == "train").collect();
    let rules: Vec<String> = practice.first().and_then(|c| c["checks"].as_array()).into_iter().flatten()
        .filter(|rule| practice.iter().all(|c| c["checks"].as_array().is_some_and(|all| all.contains(rule))))
        .map(Value::to_string)
        .collect();
    let kind = match target.split_once(':').map_or("", |x| x.0) { "tool" => "a tool's description", "subagent" => "a helper's instructions", _ => "a prompt" };
    let rules = if rules.is_empty() { String::new() } else { format!("\n\nEvery answer is checked against these rules, so the instructions should lead to answers that pass them all: {}", rules.join(" ")) };
    (summary.clone(), format!("This text is {kind}. {summary}{rules}"))
}

/// Turns each hotspot into a proposal. `defaults` are the built-in wordings by target; `rewrite` gets the
/// current wording and a counts-only summary of what went wrong, and returns the new wording (a model in
/// production, a script in tests). The proposals still have to pass their test and an administrator's yes.
pub fn propose_from_signals(root: &Config, now: u64, defaults: &[(&str, &str)], rewrite: &dyn Fn(&str, &str) -> Option<String>) -> Vec<String> {
    let mut made = Vec::new();
    for (target, bad, total) in hotspots(root, now) {
        // One open at a time, and no new try for a few days after one failed its replay or was undone:
        // the signals have not changed, and each try costs a rewrite and a replay of every case.
        let busy = proposals(root).iter().any(|p| s(p, "target") == target && match s(p, "status") {
            "proposed" | "ready" | "canary" => true,
            "failed" | "undone" => now.saturating_sub(p["ts"].as_u64().unwrap_or(0)) < COOLDOWN_MS,
            _ => false,
        });
        let Some(default) = defaults.iter().find(|d| d.0 == target).map(|d| d.1) else { continue };
        if busy {
            continue;
        }
        let current = active_value(root, &target).unwrap_or_else(|| default.to_string());
        let (summary, brief) = brief(root, &target, bad, total);
        let Some(after) = rewrite(&current, &brief).filter(|a| a.trim() != current.trim()) else { continue };
        let writer = writers::tag(root);
        if let Ok(p) = propose(root, "signals", "prompt", &target, &format!("Better wording for {}", target.split_once(':').map_or(target.as_str(), |x| x.1).replace('_', " ")), &summary, &after, &[format!("{bad} negative signals"), format!("{total} uses")]) {
            set_baseline(root, s(&p, "id"), &current);
            update(root, s(&p, "id"), |p| p["writer"] = json!(writer));
            made.push(s(&p, "id").to_string());
        }
    }
    made
}

/// What may be shared with other companies about signals: counts by kind and named thing, only where
/// at least five people-events stand behind a count, with no names, notes, or text of any kind.
pub fn shareable_signals(root: &Config, now: u64) -> Value {
    let from = now.saturating_sub(30 * DAY_MS);
    let mut by: Vec<(String, String, usize)> = Vec::new();
    for e in signals(root).iter().filter(|e| e["ts"].as_u64().unwrap_or(0) >= from) {
        let (k, t) = (s(e, "kind").to_string(), s(e, "target").to_string());
        match by.iter_mut().find(|r| r.0 == k && r.1 == t) {
            Some(r) => r.2 += 1,
            None => by.push((k, t, 1)),
        }
    }
    json!({"counts": by.into_iter().filter(|r| r.2 >= 5 && !looks_private(&r.1, &[])).map(|r| json!({"kind": r.0, "target": r.1, "n": r.2})).collect::<Vec<_>>()})
}

// ---------------------------------------------------------------------------
// Learning across companies: patterns only
// ---------------------------------------------------------------------------

fn looks_private(text: &str, own_terms: &[String]) -> bool {
    let low = text.to_lowercase();
    own_terms.iter().filter(|t| t.trim().chars().count() >= 3).any(|t| low.contains(&t.to_lowercase()))
        || text.contains('@')
        || text.contains('$')
        || text.contains("http")
        || text.chars().collect::<Vec<_>>().windows(4).any(|w| w.iter().all(|c| c.is_ascii_digit()))
        || contains_secret_pattern(text)
        || contains_host_path(text)
}

/// Adopted prompts that leave only if nothing in them could identify this company. `own_terms`
/// are the names (clients, people, the company) to look for. One leak refuses the whole export.
pub fn export_patterns(root: &Config, own_terms: &[String]) -> Result<Value, String> {
    let mut out = Vec::new();
    for p in proposals(root).iter().filter(|p| (s(p, "status") == "adopted" && s(p, "kind") == "prompt") || (s(p, "status") == "accepted" && s(p, "scope") == "ergon")) {
        for text in [s(p, "after"), s(p, "title"), s(p, "why")] {
            if looks_private(text, own_terms) {
                return Err(format!("refused: '{}' could identify this company", s(p, "target")));
            }
        }
        out.push(json!({"kind": s(p, "kind"), "scope": s(p, "scope"), "target": s(p, "target"), "title": s(p, "title"), "after": s(p, "after"), "gain": p["result"]["gain"]}));
    }
    audit(root, "exported", "", "administrator", json!({"patterns": out.len()}));
    Ok(json!({"patterns": out}))
}

/// A pattern from elsewhere is only ever a proposal here: replayed on our cases, needs our yes.
pub fn import_pattern(root: &Config, pattern: &Value) -> Result<Value, String> {
    propose(root, "shared", s(pattern, "kind"), s(pattern, "target"), s(pattern, "title"), "A pattern another company found useful", s(pattern, "after"), &[])
}

// ---------------------------------------------------------------------------
// The weekly page
// ---------------------------------------------------------------------------

fn approval_rate(sig: &[Value], from: u64, to: u64) -> Option<(usize, f64)> {
    let rows: Vec<&Value> = sig.iter().filter(|e| matches!(s(e, "kind"), "approve" | "deny") && (from..to).contains(&e["ts"].as_u64().unwrap_or(0))).collect();
    (!rows.is_empty()).then(|| (rows.len(), rows.iter().filter(|e| s(e, "kind") == "approve").count() as f64 / rows.len() as f64))
}

/// "Ergon got better this week", built only from the log and the signals.
pub fn weekly_report(root: &Config, now: u64) -> Value {
    let week = now.saturating_sub(7 * DAY_MS);
    let prior = now.saturating_sub(14 * DAY_MS);
    let log: Vec<Value> = audit_entries(root).into_iter().filter(|e| e["ts"].as_u64().unwrap_or(0) >= week).collect();
    let count = |ev: &str| log.iter().filter(|e| s(e, "event") == ev).count();
    let all = proposals(root);
    let changes: Vec<Value> = log
        .iter()
        .filter(|e| s(e, "event") == "adopted")
        .filter_map(|e| get(root, s(e, "proposal_id")))
        .map(|p| json!({"id": s(&p, "id"), "title": s(&p, "title"), "target": s(&p, "target"), "before": p["result"]["before"]["holdout"], "after": p["result"]["after"]["holdout"], "undoable": s(&p, "status") == "adopted"}))
        .collect();
    let sig = signals(root);
    let (this, last) = (approval_rate(&sig, week, now + 1), approval_rate(&sig, prior, week));
    let minutes: f64 = sig.iter().filter(|e| s(e, "kind") == "time_saved" && e["ts"].as_u64().unwrap_or(0) >= week).filter_map(|e| e["minutes"].as_f64()).sum();
    let mut friction: Vec<(String, usize)> = Vec::new();
    for e in sig.iter().filter(|e| matches!(s(e, "kind"), "friction" | "bug" | "retry" | "error" | "slow" | "abandoned" | "garbled") && e["ts"].as_u64().unwrap_or(0) >= week) {
        let key = format!("{}: {}", s(e, "kind"), s(e, "target"));
        match friction.iter_mut().find(|(k, _)| *k == key) {
            Some((_, n)) => *n += 1,
            None => friction.push((key, 1)),
        }
    }
    friction.sort_by_key(|f| std::cmp::Reverse(f.1));
    let waiting = all.iter().filter(|p| s(p, "status") == "ready").count();
    let pct = |r: &Option<(usize, f64)>| r.map_or("no data".to_string(), |(n, v)| format!("{:.0}% ({n} answers)", v * 100.0));
    let mut lines = vec![
        format!("Ergon this week: {} change(s) proposed, {} adopted, {} declined, {} undone.", count("proposed"), count("adopted"), count("denied"), count("undone")),
    ];
    if this.is_some() || last.is_some() {
        lines.push(format!("People said yes to {} of Ergon's suggestions this week, against {} the week before.", pct(&this), pct(&last)));
    }
    if minutes > 0.0 {
        lines.push(format!("Time saved: about {minutes:.0} minutes (modeled from the minutes per task your company set, not measured by a clock)."));
    }
    let measured = measured::week(root, week);
    lines.extend(measured::line(root, &measured));
    for p in all.iter().filter(|p| s(p, "status") == "accepted" && log.iter().any(|e| s(e, "event") == "accepted" && s(e, "proposal_id") == s(p, "id"))) {
        lines.push(format!("Sent to the Ergon team: {}.", s(p, "title")));
    }
    for c in &changes {
        let tail = if c["undoable"] == true { "You can undo it." } else { "It was later undone." };
        lines.push(format!("Better: {} (held-back score {:.0}% to {:.0}%). {tail}", s(c, "title"), c["before"].as_f64().unwrap_or(0.0) * 100.0, c["after"].as_f64().unwrap_or(0.0) * 100.0));
    }
    for e in sig.iter().filter(|e| s(e, "kind") == "update_held" && e["ts"].as_u64().unwrap_or(0) >= week) {
        lines.push(format!("Held back before installing: {}.", s(e, "note").trim_end_matches('.')));
    }
    // What people reported reads as filed; what the machine noticed about itself is counted in plain words, never as tool names.
    for (k, n) in friction.iter().filter(|(k, _)| k.starts_with("friction") || k.starts_with("bug")).take(5) {
        lines.push(format!("Still rough: {k} ({n} times)."));
    }
    let count_of = |kinds: &[&str]| friction.iter().filter(|(k, _)| k.split(':').next().is_some_and(|kind| kinds.contains(&kind))).map(|(_, n)| n).sum::<usize>();
    let noticed: Vec<String> = [
        (count_of(&["error"]), "step failed", "steps failed"),
        (count_of(&["garbled"]), "AI answer had to be asked for again", "AI answers had to be asked for again"),
        (count_of(&["retry", "abandoned"]), "request was stopped or asked again", "requests were stopped or asked again"),
        (count_of(&["slow"]), "step was slow", "steps were slow"),
    ]
    .into_iter()
    .filter(|(n, ..)| *n > 0)
    .map(|(n, one, many)| format!("{n} {}", if n == 1 { one } else { many }))
    .collect();
    if !noticed.is_empty() {
        lines.push(format!("Along the way: {}.", noticed.join(", ")));
    }
    lines.extend(writers::line(root));
    let (made, passed, kept) = crate::self_improve::fixer_record(&root.data_dir);
    if made >= 2 {
        lines.push(format!("Ergon's tool fixer: {passed} of its {made} fixes to shared tools passed their replay test, {kept} still in use."));
    }
    let (kept, fresh, runnable) = mistakes::counts(root, now);
    if fresh > 0 {
        lines.push(format!("Kept {fresh} new mistake(s) from this week as permanent tests, {kept} in all."));
    }
    if waiting > 0 {
        lines.push(format!("{waiting} suggestion(s) are waiting for your decision."));
    }
    json!({"generated_ms": now, "proposed": count("proposed"), "adopted": count("adopted"), "denied": count("denied"), "undone": count("undone"), "auto_undone": count("auto_undo"),
        "approval_this_week": this.map(|t| t.1), "approval_last_week": last.map(|t| t.1), "minutes_saved_modeled": minutes, "minutes_saved_measured": measured["minutes_saved"], "measured": measured, "changes": changes,
        "friction": friction.iter().take(5).map(|(k, n)| json!({"what": k, "count": n})).collect::<Vec<_>>(), "waiting": waiting, "paused": paused(root), "auto_propose": auto_propose_on(root), "audit_intact": verify_audit(root), "mistakes": {"kept": kept, "new": fresh, "runnable": runnable}, "writer": writers::report(root), "text": lines.join("\n")})
}

/// The weekly page, plus a line when Ergon's own real-AI check is red (`ai_check` is the updater's view of it).
pub fn with_ai_check(mut report: Value, ai_check: &Value) -> Value {
    if ai_check["passed"] == false {
        let on = ai_check["at"].as_str().and_then(|a| a.get(..10)).unwrap_or("?");
        let line = format!("Ergon's own AI check failed on {on}, so its newest changes are not proven yet. Hold off on updating until it passes.");
        report["text"] = json!(format!("{}\n{line}", s(&report, "text")));
        report["ai_check_red"] = json!(true);
    }
    report
}

/// Queue plus the latest report, for the Company page.
pub fn overview(root: &Config, now: u64) -> Value {
    let mut q: Vec<Value> = proposals(root);
    q.reverse();
    json!({"proposals": q.into_iter().take(50).map(|p| json!({"id": s(&p, "id"), "title": s(&p, "title"), "kind": s(&p, "kind"), "scope": s(&p, "scope"), "target": s(&p, "target"), "status": s(&p, "status"), "why": s(&p, "why"), "result": p["result"], "source": s(&p, "source"), "live": p["live"]})).collect::<Vec<_>>(), "auto_approve": {"company": auto_approve_on(root, "company"), "ergon": auto_approve_on(root, "ergon")}, "report": weekly_report(root, now)})
}
