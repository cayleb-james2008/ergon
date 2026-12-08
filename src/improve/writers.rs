//! The writer of improvements gets improved too (docs/SELF-IMPROVEMENT.md, "The improvers improve").
//!
//! When people keep turning a prompt, a tool's description or a helper's instructions down, the model rewrites
//! it. One short set of instructions tells it how to write that rewrite. Those instructions used to be fixed.
//! Here they are a target like any other (`writer:wording`), with a few differences: they are scored by how
//! their own proposals fare, a better version is written from what went wrong on practice cases, and it is
//! tested by writing rewrites on cases it was never shown and replaying each rewrite the way any proposal is.
//! The gates (minimum gain, guard cases, caps, protected areas, pause, undo) are code, never wording.
//!
//! Scoring needs no new ledger: a proposal the writer made carries the fingerprint of its instructions
//! (`writer`), and what became of it is already in the queue.

use super::*;
use crate::harness_memory::contains_secret_pattern;
use crate::playbooks::contains_host_path;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Targets that start like this are the improvers' own instructions.
pub const PREFIX: &str = "writer:";
pub const WORDING: &str = "writer:wording";
pub const BUILT_IN: &str = "You improve written instructions for an office assistant. Keep them short and keep every rule they already have.";
/// What the writer is told when it is asked to write better instructions for the writer.
const META: &str = "You improve the instructions an assistant follows when it rewrites other written instructions (a prompt, a tool's description or a helper's instructions) because people keep turning the old text down. You see the current instructions and what happened on practice cases: the text to improve, what the assistant wrote, and whether the new text passed its checks. Write better instructions for that assistant. Plain and general: they must work for any text, so name no company, person, number or case. Keep every rule in the current instructions that still helps. Under 900 characters. Reply with the new instructions only.";
/// Each practice case is written for this many times by each writer, so one lucky or unlucky answer does not decide.
const RUNS: usize = 2;
const PARALLEL: usize = 6;
/// The writer's own proposals needed before its record says anything, and the share that must have failed for it to be looked at.
const MIN_PROPOSALS: usize = 2;
/// Of its own proposals made in use, this many must be finished before the live check may undo it.
const MIN_LIVE: usize = 5;

/// A runner turns (instructions, input) into the model's text. Same as the loop's, and safe to share between threads.
pub type Run<'a> = &'a (dyn Fn(&str, &str) -> Result<String, String> + Sync);

/// The instructions in force: an adopted version, or the built-in text.
pub fn instructions(root: &Config) -> String {
    active_value(root, WORDING).unwrap_or_else(|| BUILT_IN.to_string())
}

/// What the writer is asked each time. Fixed in code: only the instructions above it change.
pub fn ask(current: &str, brief: &str) -> String {
    format!("Current instructions:\n{current}\n\nWhat went wrong: {brief}\n\nA draft with a blank such as [name] or [date] left in it is thrown away, so never ask for placeholders: a missing detail is simply left out.\n\nWrite the improved instructions only.")
}

fn fingerprint(text: &str) -> String {
    sha256_hex(text.trim().as_bytes())[..8].to_string()
}

/// Which writer made a proposal: the fingerprint of the instructions in force when it did.
pub fn tag(root: &Config) -> String {
    fingerprint(&instructions(root))
}

/// (failed replay, finished) for the proposals a writer made. Proposals from before writers were tagged belong to the built-in one.
fn record(root: &Config, writer: &str) -> (usize, usize) {
    let mine: Vec<Value> = proposals(root).into_iter().filter(|p| s(p, "source") == "signals" && s(p, "target") != WORDING && p["result"].is_object()
        && p["writer"].as_str().map_or(fingerprint(BUILT_IN) == writer, |w| w == writer)).collect();
    (mine.iter().filter(|p| p["result"]["passed"] != true).count(), mine.len())
}

/// One piece of wording the writer can practise on: a target with recorded cases.
pub struct Situation {
    pub target: String,
    pub current: String,
    pub brief: String,
    /// Held back: the writer's instructions are judged on these, and whoever writes better instructions never sees them.
    pub held_back: bool,
}

/// Every target with cases to replay, in the state a hotspot would find it. About a third are shown to whoever writes
/// better instructions, picked by the target's name so it never changes.
pub fn situations(root: &Config, defaults: &[(&str, &str)]) -> Vec<Situation> {
    let from = now_millis().saturating_sub(14 * DAY_MS);
    defaults.iter().filter(|d| !d.0.starts_with(PREFIX) && cases(root, d.0).iter().any(|c| s(c, "split") == "holdout")).map(|(target, default)| {
        let recent: Vec<Value> = signals(root).into_iter().filter(|e| s(e, "target") == *target && e["ts"].as_u64().unwrap_or(0) >= from).collect();
        let bad = recent.iter().filter(|e| s(e, "kind") != "approve").count();
        // Practice with a plain count when the product has seen too little of this one.
        let (bad, total) = if recent.is_empty() { (6, 8) } else { (bad, recent.len()) };
        Situation {
            target: target.to_string(),
            current: active_value(root, target).unwrap_or_else(|| default.to_string()),
            brief: brief(root, target, bad, total).1,
            held_back: u8::from_str_radix(&sha256_hex(target.as_bytes())[..2], 16).unwrap_or(0) % 3 != 0,
        }
    }).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Verdict {
    /// The rewrite passed its replay the way any proposal must.
    Pass,
    Fail,
    /// The rewrite broke a guard case, or is something no proposal may contain.
    Broke,
    /// The model gave nothing: neither a win nor a loss for the writer.
    Unknown,
}

struct Judged {
    verdict: Verdict,
    wrote: String,
    unmet: Vec<String>,
}

fn describe(check: &Value) -> String {
    let (v, n) = (s(check, "value"), check["n"].as_u64().unwrap_or(0));
    match s(check, "type") {
        "output_contains" => format!("the answer must contain \"{v}\""),
        "output_not_contains" => format!("the answer must not contain \"{v}\""),
        "output_any" => format!("the answer must contain one of: {v}"),
        "max_words" => format!("at most {n} words"),
        "min_words" => format!("at least {n} words"),
        "no_placeholder" => "no blanks such as [name] left in".to_string(),
        other => other.replace('_', " "),
    }
}

/// The rules a rewrite still missed, most common first.
fn unmet(cs: &[Value], scored: &Value) -> Vec<String> {
    let mut count: Vec<(String, usize)> = Vec::new();
    for (c, row) in cs.iter().zip(scored["rows"].as_array().into_iter().flatten()) {
        for (k, ok) in c["checks"].as_array().into_iter().flatten().zip(row["passed"].as_array().into_iter().flatten()) {
            if *ok == json!(false) {
                let d = describe(k);
                match count.iter_mut().find(|x| x.0 == d) {
                    Some(x) => x.1 += 1,
                    None => count.push((d, 1)),
                }
            }
        }
    }
    count.sort_by_key(|x| std::cmp::Reverse(x.1));
    count.into_iter().take(3).map(|(d, n)| format!("{d} (missed on {n} of {} cases)", cs.len())).collect()
}

/// One writer, one practice case: the rewrite it writes, replayed against the old wording the way any proposal is.
fn judge(sit: &Situation, before: &Value, cs: &[Value], writer: &str, run: Run) -> Judged {
    let wrote = match run(writer, &ask(&sit.current, &sit.brief)) {
        Ok(t) if !t.trim().is_empty() => t.trim().to_string(),
        _ => return Judged { verdict: Verdict::Unknown, wrote: String::new(), unmet: Vec::new() },
    };
    if wrote.chars().count() > MAX_TEXT || contains_secret_pattern(&wrote) || contains_host_path(&wrote) {
        return Judged { verdict: Verdict::Broke, wrote: clip(&wrote, 300), unmet: Vec::new() };
    }
    let after = replay(&sit.target, &wrote, cs, run);
    let (gain, regressions, guard) = compare(before, &after);
    let verdict = if guard > 0 { Verdict::Broke } else if gain >= MIN_GAIN && regressions == 0 { Verdict::Pass } else { Verdict::Fail };
    Judged { verdict, wrote, unmet: unmet(cs, &after) }
}

fn cases_of(root: &Config, target: &str) -> Vec<Value> {
    mistakes::with_standing_checks(root, target, cases(root, target))
}

/// `f` over every item, a few at a time, in order.
fn par_map<T: Sync, R: Send>(items: &[T], f: &(dyn Fn(&T) -> R + Sync)) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new((0..items.len()).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..PARALLEL.min(items.len()) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(item) = items.get(i) else { break };
                let r = f(item);
                out.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
            });
        }
    });
    out.into_inner().unwrap_or_else(|e| e.into_inner()).into_iter().flatten().collect()
}

/// Writes for every held-back practice case with both sets of instructions and compares how often the rewrites pass.
/// `None` when the model was too often silent for the numbers to mean anything.
pub fn evaluate(root: &Config, held: &[&Situation], current: &str, candidate: &str, run: Run) -> Option<Value> {
    let cs: Vec<Vec<Value>> = held.iter().map(|x| cases_of(root, &x.target)).collect();
    let idx: Vec<usize> = (0..held.len()).collect();
    let before = par_map(&idx, &|i| replay(&held[*i].target, &held[*i].current, &cs[*i], run));
    let jobs: Vec<(usize, usize)> = idx.iter().flat_map(|i| (0..2).flat_map(move |w| (0..RUNS).map(move |_| (*i, w)))).collect();
    let done = par_map(&jobs, &|(i, w)| judge(held[*i], &before[*i], &cs[*i], if *w == 0 { current } else { candidate }, run));
    let of = |i: usize, w: usize| -> Vec<Verdict> { jobs.iter().zip(&done).filter(|(j, _)| **j == (i, w)).map(|(_, d)| d.verdict).filter(|v| *v != Verdict::Unknown).collect() };
    let answered = |w: usize| idx.iter().map(|i| of(*i, w).len()).sum::<usize>();
    if answered(0) * 4 < held.len() * RUNS * 3 || answered(1) * 4 < held.len() * RUNS * 3 {
        return None;
    }
    let share = |v: &[Verdict]| v.iter().filter(|x| **x == Verdict::Pass).count() as f64 / v.len().max(1) as f64;
    let mean = |w: usize| r4(idx.iter().filter(|i| !of(**i, w).is_empty()).map(|i| share(&of(*i, w))).sum::<f64>() / idx.iter().filter(|i| !of(**i, w).is_empty()).count().max(1) as f64);
    let (b, a) = (mean(0), mean(1));
    // Worse than now: where every answer of the current writer passed and none of the new one's did, or the new one broke a guard the current one never did.
    let regressions = idx.iter().filter(|i| { let (x, y) = (of(**i, 0), of(**i, 1)); !x.is_empty() && x.iter().all(|v| *v == Verdict::Pass) && !y.is_empty() && !y.contains(&Verdict::Pass) }).count();
    let guard = idx.iter().filter(|i| of(**i, 1).contains(&Verdict::Broke) && !of(**i, 0).contains(&Verdict::Broke)).count();
    let gain = r4(a - b);
    let pass = gain >= MIN_GAIN && regressions == 0 && guard == 0;
    Some(json!({
        "cases": held.len(), "runs": RUNS, "before": {"holdout": b, "all": b}, "after": {"holdout": a, "all": a},
        "gain": gain, "regressions": regressions, "guard_failures": guard, "passed": pass,
        "by_case": idx.iter().map(|i| json!({"target": held[*i].target, "before": share(&of(*i, 0)), "after": share(&of(*i, 1))})).collect::<Vec<_>>(),
        "reason": if pass { "its rewrites pass more often on practice cases it was not shown, and none that passed before fail now".to_string() }
                  else if guard > 0 { format!("it broke a guard case on {guard} practice case(s) the current writer never broke") }
                  else if regressions > 0 { format!("{regressions} practice case(s) its rewrites passed every time before now fail every time") }
                  else { "not better enough on held-back practice cases".to_string() },
    }))
}

/// What the writer is shown about the practice cases it was allowed to see.
fn lessons(current: &str, train: &[&Situation], seen: &[Judged]) -> String {
    let mut out = format!("Current instructions:\n{current}\n\nPractice cases:\n");
    for (i, (sit, j)) in train.iter().zip(seen).enumerate() {
        let result = match j.verdict {
            Verdict::Pass => "passed its checks".to_string(),
            Verdict::Broke => "broke a rule that must never break".to_string(),
            _ => format!("failed its checks{}", if j.unmet.is_empty() { String::new() } else { format!("; still missed: {}", j.unmet.join("; ")) }),
        };
        out += &format!("\n{}. Text to improve:\n{}\nWhat was asked: {}\nWhat it wrote:\n{}\nResult: {result}\n", i + 1, clip(&sit.current, 400), clip(&sit.brief, 500), clip(&j.wrote, 500));
    }
    out + "\nWrite the improved instructions only."
}

/// Companies being looked at right now (a look takes minutes, and the loop comes round again).
static RUNNING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// One look at the writer. Only when its own proposals keep failing replay, at most once a day and once every few days after a
/// try: it writes with the current instructions on practice cases it may see, asks for better instructions, and tests them on the
/// held-back ones. A pass is adopted by the company rule (no card), a miss is kept as "tested, did not help". Returns the proposal.
pub fn cycle(root: &Config, now: u64, defaults: &[(&str, &str)], run: Run) -> Option<String> {
    let current = instructions(root);
    let (failed, total) = record(root, &fingerprint(&current));
    if total < MIN_PROPOSALS || failed * 3 < total {
        return None;
    }
    {
        let mut busy = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
        if busy.contains(&root.data_dir) {
            return None;
        }
        busy.push(root.data_dir.clone());
    }
    let out = look(root, now, defaults, run, &current, failed, total);
    RUNNING.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != root.data_dir);
    out
}

fn look(root: &Config, now: u64, defaults: &[(&str, &str)], run: Run, current: &str, failed: usize, total: usize) -> Option<String> {
    let last = proposals(root).iter().filter(|p| s(p, "target") == WORDING).map(|p| p["ts"].as_u64().unwrap_or(0)).max().unwrap_or(0);
    let looked = read(root, "state.json", json!({}))["writer_looked"].as_u64().unwrap_or(0);
    if now.saturating_sub(last) < COOLDOWN_MS || now.saturating_sub(looked) < DAY_MS || paused(root) {
        return None;
    }
    let sits = situations(root, defaults);
    let (train, held): (Vec<&Situation>, Vec<&Situation>) = sits.iter().partition(|x| !x.held_back);
    if train.is_empty() || held.len() < 2 {
        return None;
    }
    locked(|| {
        let mut st = read(root, "state.json", json!({}));
        st["writer_looked"] = json!(now);
        write(root, "state.json", &st);
    });
    let seen = par_map(&train, &|x| { let cs = cases_of(root, &x.target); judge(x, &replay(&x.target, &x.current, &cs, run), &cs, current, run) });
    if !seen.iter().any(|j| matches!(j.verdict, Verdict::Fail | Verdict::Broke)) {
        return None;
    }
    let candidate = run(META, &lessons(current, &train, &seen)).ok()?.trim().to_string();
    // Nothing a proposal may never contain is even tested.
    if candidate.is_empty() || candidate == current.trim() || candidate.chars().count() > 1200 || contains_secret_pattern(&candidate) || contains_host_path(&candidate) {
        return None;
    }
    let result = evaluate(root, &held, current, &candidate, run)?;
    let why = format!("{failed} of its last {total} proposals failed their replay test");
    let p = propose(root, "signals", "prompt", WORDING, "Ergon writes its own improvements better", &why, &candidate, &[format!("{} practice cases it was not shown", held.len()), format!("{} it was shown", train.len())]).ok()?;
    let id = s(&p, "id").to_string();
    set_baseline(root, &id, current);
    let pass = result["passed"] == true;
    update(root, &id, |p| {
        p["status"] = json!(if pass { "ready" } else { "failed" });
        p["result"] = result.clone();
        p["writer"] = json!("meta");
    });
    audit(root, if pass { "ready" } else { "failed_replay" }, &id, "system", result);
    if pass && auto_approve_on(root, "company") {
        let _ = approve(root, &id, "auto-rule");
    }
    Some(id)
}

/// The live check: once the newest writer has made enough proposals in use, it is undone if they pass replay clearly less often
/// than the old writer's rewrites did on practice cases.
pub fn watch(root: &Config) {
    let all = proposals(root);
    let Some(p) = all.iter().rev().find(|p| s(p, "target") == WORDING && s(p, "status") == "adopted") else { return };
    let (failed, total) = record(root, &fingerprint(s(p, "after")));
    let old = p["result"]["before"]["holdout"].as_f64().unwrap_or(0.0);
    if total < MIN_LIVE {
        return;
    }
    let rate = r4(1.0 - failed as f64 / total as f64);
    if rate < old - WORSE_BY && undo(root, s(p, "id"), "system", "its own proposals passed replay less often than the old writer's did").is_ok() {
        audit(root, "auto_undo", s(p, "id"), "system", json!({"new": {"proposals": total, "passed": rate}, "old_on_practice": old}));
    }
}

/// How the writer is doing, for the weekly page and the Company page.
pub fn report(root: &Config) -> Value {
    let now_tag = tag(root);
    let (failed, total) = record(root, &now_tag);
    let rewrites = active(root)[WORDING]["history"].as_array().map_or(0, Vec::len);
    let (mut all_failed, mut all_total) = (0, 0);
    for t in proposals(root).iter().filter(|p| s(p, "source") == "signals" && s(p, "target") != WORDING && p["result"].is_object()) {
        all_total += 1;
        all_failed += usize::from(t["result"]["passed"] != true);
    }
    json!({"rewrites": rewrites, "now": {"made": total, "passed": total - failed}, "earlier": {"made": all_total - total, "passed": (all_total - total) - (all_failed - failed)}})
}

/// One plain line, only when there is something to say.
pub fn line(root: &Config) -> Option<String> {
    let r = report(root);
    let (n, e, rewrites) = (&r["now"], &r["earlier"], r["rewrites"].as_u64().unwrap_or(0));
    let (made, passed) = (n["made"].as_u64().unwrap_or(0), n["passed"].as_u64().unwrap_or(0));
    if rewrites > 0 && made > 0 {
        let times = if rewrites == 1 { "once".to_string() } else { format!("{rewrites} times") };
        Some(format!("Ergon's improvement writer rewrote itself {times}. Since then {passed} of its {made} proposals passed replay (before: {} of {}).", e["passed"], e["made"]))
    } else if rewrites == 0 && made >= 3 {
        Some(format!("Ergon's improvement writer: {passed} of its {made} proposals passed their replay test."))
    } else {
        None
    }
}
