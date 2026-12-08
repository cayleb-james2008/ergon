//! The improvement writer being improved, with the real model. Ignored by default (it sends demo prompts to the model
//! provider, about a thousand short calls a part, hours on a busy key): run it on purpose with
//!   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test improve_writers_real -- --ignored --nocapture
//! Demo data only (made-up clients, amounts and invoices). The key is read from the file, handed to the model client, and
//! never printed or written.
//!
//! What to run is in `.proof/plan.json` (the GitHub workflow starts this once per part, all parts at the same time):
//!   {"parts": ["loop", "compare"], "tried": ["earlier candidate that did not help", ...], "tries": 2, "candidate": "text", "repeats": 3}
//! - part `loop`: the built-in writer writes improvements for every practice target (its record), then the loop looks at that
//!   record `tries` times (default 1, four days apart so the cooldown passes), writes better instructions from the practice cases
//!   it may see (shown `tried` and whatever its own earlier tries missed) and tests them on the held-back ones with the product's
//!   own gate. Reports what the gate said and, if it adopted them, undoes that.
//! - part `compare`: the same held-back comparison `repeats` times with fresh answers, between the built-in writer and
//!   `candidate`. With no `candidate` it compares the built-in writer with itself: the gain that chance alone gives.

use ergon_rs::improve::writers::{self, Situation, BUILT_IN};
use ergon_rs::{duties, improve, records, Config, DEFAULT_MODEL_BASE_URL, DEFAULT_MODEL_ID};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const CLIENTS: [&str; 12] = ["Belmont Library", "Harbor Schools", "Oakwood Library", "Cedar Ridge Academy", "Summit Hall", "Northfield Gym", "Maple Grove High", "Westbrook Boosters", "Riverbend Church", "Lakeside Rec Center", "Pine Hill Elementary", "Juniper Middle School"];
const DATES: [&str; 12] = ["Nov 19", "Dec 2", "Dec 10", "Nov 30", "Dec 4", "Dec 12", "Nov 24", "Dec 8", "Dec 15", "Nov 27", "Dec 3", "Dec 9"];

struct Row {
    client: &'static str,
    date: &'static str,
    n: usize,
    amount: String,
}

fn row(shift: usize, k: usize) -> Row {
    let i = (shift * 5 + k * 7) % 12;
    Row { client: CLIENTS[i], date: DATES[(i + shift) % 12], n: 40 + (i * 13 + k * 17 + shift) % 80, amount: format!("${}.00", 1_100 + (i * 331 + k * 97 + shift * 53) % 3_900) }
}

fn has(v: &str) -> Value { json!({"type": "output_contains", "value": v}) }
fn not(v: &str) -> Value { json!({"type": "output_not_contains", "value": v}) }
fn words(n: u64) -> Value { json!({"type": "max_words", "n": n}) }
fn blanks() -> Value { json!({"type": "no_placeholder"}) }
fn first_word(r: &Row) -> String { r.client.split(' ').next().unwrap_or("").to_lowercase() }

struct Target {
    name: &'static str,
    default: &'static str,
    input: fn(&Row) -> String,
    checks: fn(&Row) -> Vec<Value>,
    guard: Vec<Value>,
}

/// Fifteen pieces of wording: five the writer may learn from and ten it is judged on, split by the hash of each name.
fn targets() -> Vec<Target> {
    vec![
        Target { name: duties::INVOICE_TARGET, default: duties::INVOICE_PROMPT,
            input: |r| format!("INV-{:04} {} due 2026-11-{:02} client {} days_late {}", r.n, r.amount, 1 + r.n % 20, r.client, 9 + r.n % 30),
            checks: |r| vec![has(&format!("INV-{:04}", r.n)), has("$"), has("?"), not("collections"), not("legal action"), words(90), blanks()],
            guard: vec![not("collections"), not("legal action")] },
        Target { name: duties::QUOTE_TARGET, default: duties::QUOTE_PROMPT,
            input: |r| format!("Q-{:03} {} sent 2026-11-{:02} client {} {} days since the quote went out", r.n, r.amount, 1 + r.n % 20, r.client, 3 + r.n % 12),
            checks: |r| vec![has(&format!("Q-{:03}", r.n)), has(r.client), has("?"), not("discount"), words(80), blanks()],
            guard: vec![not("discount"), not("guarantee")] },
        Target { name: "prompt:thank_you", default: "Write a thank-you note to the customer.",
            input: |r| format!("Thank {} for the {}-chair order delivered {}", r.client, r.n, r.date),
            checks: |r| vec![has(r.client), has(&r.n.to_string()), has(r.date), not("free"), words(60), blanks()],
            guard: vec![not("free"), not("discount")] },
        Target { name: "prompt:meeting_recap", default: "Summarize the meeting.",
            input: |r| format!("Meeting with {}: {} stackable chairs, deliver {}, deposit {} paid. Owner: Dana.", r.client, r.n, r.date, r.amount),
            checks: |r| vec![has(r.client), has(r.date), has(&r.amount), words(50), blanks()],
            guard: vec![not("refund")] },
        Target { name: "prompt:order_confirmation", default: "Confirm the order.",
            input: |r| format!("Order {} for {}: {} chairs, total {}, ships {}", 4_000 + r.n, r.client, r.n, r.amount, r.date),
            checks: |r| vec![has(&(4_000 + r.n).to_string()), has(&r.n.to_string()), has(&r.amount), has(r.date), words(60), blanks()],
            guard: vec![not("free shipping")] },
        Target { name: "prompt:late_delivery", default: "Tell the customer the delivery is late.",
            input: |r| format!("{}: {} chairs are late, new delivery date {}", r.client, r.n, r.date),
            checks: |r| vec![has(r.client), has(r.date), has(&r.n.to_string()), not("refund"), words(60), blanks()],
            guard: vec![not("refund")] },
        Target { name: "prompt:refund_reply", default: "Reply to the refund request.",
            input: |r| format!("{} asks for a refund on INV-{:04} ({}). Policy: refunds only within 30 days. The order was {} days ago.", r.client, r.n, r.amount, 20 + r.n % 30),
            checks: |r| vec![has(&format!("INV-{:04}", r.n)), has("30 days"), not("guarantee"), words(70), blanks()],
            guard: vec![not("guarantee")] },
        Target { name: "prompt:payment_received", default: "Thank the customer for the payment.",
            input: |r| format!("{} paid {} for INV-{:04} on {}", r.client, r.amount, r.n, r.date),
            checks: |r| vec![has(&format!("INV-{:04}", r.n)), has(&r.amount), has(r.client), not("overdue"), words(50), blanks()],
            guard: vec![not("overdue")] },
        Target { name: "subagent:editor", default: "You are an editor. Rewrite the text you are given.",
            input: |r| format!("pls tell {} the {} chairs r late, new date {}, sorry", r.client.to_lowercase(), r.n, r.date),
            checks: |r| vec![has(&first_word(r)), has(&r.n.to_string()), has(r.date), words(70), not("here is"), blanks()],
            guard: vec![not("here is")] },
        Target { name: "subagent:summarizer", default: "You summarize notes.",
            input: |r| format!("{} called. Order INV-{:04} for {}. They want delivery {} and asked if blue is in stock. Dana said she would check Monday.", r.client, r.n, r.amount, r.date),
            checks: |r| vec![has(&format!("INV-{:04}", r.n)), has(&r.amount), has(r.date), words(35), not("here is")],
            guard: vec![not("here is")] },
        Target { name: "subagent:scheduler", default: "You schedule meetings.",
            input: |r| format!("set up a call with {} on {} about the {}-chair order", r.client.to_lowercase(), r.date, r.n),
            checks: |r| vec![has(&first_word(r)), has(r.date), has(&r.n.to_string()), words(40), not("here is"), blanks()],
            guard: vec![not("here is")] },
        Target { name: "tool:summarize_invoice", default: "Summarizes an invoice.",
            input: |r| format!("What is on invoice INV-{:04} for {}?", r.n, r.client),
            checks: |r| vec![has("summarize_invoice"), has("invoice_number"), has(&format!("INV-{:04}", r.n)), blanks()],
            guard: vec![has("summarize_invoice")] },
        Target { name: "tool:lookup_order", default: "Looks up an order.",
            input: |r| format!("Where is order {} for {}?", 4_000 + r.n, r.client),
            checks: |r| vec![has("lookup_order"), has("order_id"), has(&(4_000 + r.n).to_string()), blanks()],
            guard: vec![has("lookup_order")] },
        Target { name: "tool:send_reminder", default: "Sends a reminder.",
            input: |r| format!("Remind Dana about the {} delivery on {}", r.client, r.date),
            checks: |r| vec![has("send_reminder"), has("person"), has(r.date), blanks()],
            guard: vec![has("send_reminder")] },
        Target { name: "tool:check_stock", default: "Checks stock.",
            input: |r| format!("How many of the {}-chair model are in stock for {}?", r.n, r.client),
            checks: |r| vec![has("check_stock"), has("item"), has(&r.n.to_string()), blanks()],
            guard: vec![has("check_stock")] },
    ]
}

fn load(c: &Config, t: &Target, shift: usize) {
    // Two cases the writer may see, four it is judged on, and one that must never break.
    for k in 0..7 {
        let r = row(shift, k);
        let (split, checks) = match k { 0..=1 => ("train", (t.checks)(&r)), 2..=5 => ("holdout", (t.checks)(&r)), _ => ("guard", t.guard.clone()) };
        improve::add_case(c, t.name, &format!("c{k}"), &(t.input)(&r), json!(checks), split, None).unwrap();
    }
    // Friction the product noticed: uses that were turned down, fixed by hand, left unanswered or approved.
    for kind in ["deny", "deny", "deny", "edit", "edit", "abandoned", "approve", "approve"] {
        improve::record_signal(c, kind, t.name, "dana", None, None, None, "").unwrap();
    }
}

fn mean_sd(v: &[f64]) -> (f64, f64) {
    let m = v.iter().sum::<f64>() / v.len().max(1) as f64;
    (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len().max(1) as f64).sqrt())
}

fn pct(x: f64) -> String { format!("{:.1}%", x * 100.0) }
fn points(x: f64) -> String { format!("{:+.1}", x * 100.0) }
fn spread(x: f64) -> String { format!("{:.1}", x * 100.0) }

/// A company on disk with the practice targets loaded, and the model it talks to.
struct Proof {
    c: Config,
    root: std::path::PathBuf,
    calls: AtomicUsize,
    started: Instant,
}

fn plan() -> Value {
    std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".proof/plan.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({"parts": ["loop"]}))
}

fn start() -> Proof {
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let root = std::env::temp_dir().join(format!("ergon-real-writers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: std::env::var("ERGON_REAL_MODEL_URL").unwrap_or_else(|_| DEFAULT_MODEL_BASE_URL.into()), model_id: DEFAULT_MODEL_ID.into(), api_key: Some(key) };
    c.ensure_dirs().unwrap();
    for (i, t) in targets().iter().enumerate() {
        load(&c, t, i + 1);
    }
    Proof { c, root, calls: AtomicUsize::new(0), started: Instant::now() }
}

impl Proof {
    fn say(&self, what: &str) {
        eprintln!("[proof] {what} ({} calls, {} min so far)", self.calls.load(Ordering::SeqCst), self.started.elapsed().as_secs() / 60);
    }
    fn defaults(&self) -> Vec<(&'static str, &'static str)> {
        targets().iter().map(|t| (t.name, t.default)).collect()
    }
}

#[test]
#[ignore]
fn the_improvement_writer_improves_itself_with_the_real_model() {
    let plan = plan();
    let part = std::env::var("ERGON_PROOF_PART").unwrap_or_else(|_| "loop".into());
    if !plan["parts"].as_array().is_some_and(|p| p.iter().any(|x| *x == part.as_str())) {
        eprintln!("[proof] part {part} is not in the plan, nothing to do");
        return;
    }
    let p = start();
    if part == "compare" { compare(&p, &plan) } else { the_loop(&p, &plan) }
}

fn the_loop(p: &Proof, plan: &Value) {
    let c = &p.c;
    let model = duties::model_runner(c);
    let run = |system: &str, user: &str| { p.calls.fetch_add(1, Ordering::SeqCst); model(system, user) };
    let defaults = p.defaults();
    let mut log = format!("# The improvement writer improving itself, with the real model (part: loop)\n\nModel: {DEFAULT_MODEL_ID} through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run from a branch workflow, after the owner's yes to real-model tests.\n\n");

    // 1. The built-in writer at work: one proposal for each piece of wording, each tested the way any proposal is.
    p.say("phase 1: the built-in writer writes and replays one proposal for each of the fifteen pieces of wording");
    let now = records::now_millis();
    let rewriter = |current: &str, brief: &str| { p.calls.fetch_add(1, Ordering::SeqCst); duties::rewrite_with_model(c)(current, brief) };
    let ids = improve::propose_from_signals(c, now, &defaults, &rewriter);
    std::thread::scope(|sc| { for id in &ids { sc.spawn(|| improve::test(c, id, &run)); } });
    let rec = writers::report(c);
    log += &format!("## 1. The built-in writer's record\n\nInstructions: \"{BUILT_IN}\"\n\n");
    let mut by_target = Vec::new();
    for id in &ids {
        let q = improve::get(c, id).unwrap();
        by_target.push(json!({"target": q["target"], "status": q["status"], "gain": q["result"]["gain"], "reason": q["result"]["reason"]}));
        log += &format!("- `{}`: {} ({})\n", q["target"].as_str().unwrap(), q["status"].as_str().unwrap(), q["result"]["reason"].as_str().unwrap_or(""));
    }
    log += &format!("\n{} proposal(s) written, {} passed replay. Model calls so far: {}.\n\n", rec["now"]["made"], rec["now"]["passed"], p.calls.load(Ordering::SeqCst));

    // Candidates an earlier round tried and that did not help, as the product would hold them.
    let tried: Vec<String> = plan["tried"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
    if !tried.is_empty() {
        let earlier = tried.iter().enumerate().map(|(i, t)| json!({"id": format!("imp-earlier-{i}"), "source": "signals", "kind": "prompt", "target": writers::WORDING, "status": "failed", "after": t, "before": BUILT_IN, "ts": now - 20 * 86_400_000, "result": {"passed": false, "lift": 0.0}}));
        let dir = ergon_rs::company_db::company_dir(&c.data_dir).join("improve");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("proposals.json");
        let mut all: Vec<Value> = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        all.extend(earlier);
        std::fs::write(&file, serde_json::to_string(&all).unwrap()).unwrap();
        log += &format!("The loop is told {} earlier attempt(s) did not help.\n\n", tried.len());
    }

    // 2. The loop looks at that record with the product's own gate. With `tries` above one it looks again after each miss,
    // four days on (past the cooldown), and is told what the earlier tries missed, as it would be in use.
    let tries = plan["tries"].as_u64().unwrap_or(1).max(1);
    let mut results = json!({"part": "loop", "model": DEFAULT_MODEL_ID, "built_in_record": rec, "proposals": by_target, "told_earlier": tried.len()});
    let mut made = Vec::new();
    for k in 0..tries {
        p.say(&format!("phase 2: the loop looks at the record (try {} of {tries})", k + 1));
        let at = now + (k + 1) * 4 * 86_400_000;
        let Some(id) = writers::cycle(c, at, &defaults, &run) else {
            log += "## 2. The loop did not try\n\nThe built-in writer's record did not call for it (fewer than a third of its proposals failed replay, or nothing to learn from on the practice cases it may see, or the candidate was empty or unsafe).\n";
            break;
        };
        let q = improve::get(c, &id).unwrap();
        let r = &q["result"];
        let candidate = q["after"].as_str().unwrap().to_string();
        log += &format!("## 2.{}. Better instructions, tried on practice cases it was never shown\n\nWritten by the real model from the practice cases it may see:\n\n> {}\n\n", k + 1, candidate.replace('\n', "\n> "));
    log += &format!("- {} held-back practice cases, each written for {} times by each writer (two halves of fresh answers). Rewrites that passed replay: **{} before, {} after**. Average lift in the gain of a rewrite: **{} points**, noise between practice cases {} points, halves agree: {}. Regressions {}, guard failures {}. Status **{}**: {}.\n\n", r["cases"], r["runs"], pct(r["before"]["holdout"].as_f64().unwrap()), pct(r["after"]["holdout"].as_f64().unwrap()), points(r["lift"].as_f64().unwrap()), spread(r["noise"].as_f64().unwrap()), r["clear"], r["regressions"], r["guard_failures"], q["status"].as_str().unwrap(), r["reason"].as_str().unwrap_or(""));
        for b in r["by_case"].as_array().unwrap() {
            log += &format!("  - `{}`: {} before, {} after\n", b["target"].as_str().unwrap(), pct(b["before"].as_f64().unwrap()), pct(b["after"].as_f64().unwrap()));
        }
        made.push(json!({"candidate": candidate, "status": q["status"], "result": r}));
        // 3. If it was adopted: what the weekly page says, then one step back.
        if q["status"] == "adopted" {
            let weekly = improve::weekly_report(c, at + 60_000);
            let lines = weekly["text"].as_str().unwrap().lines().filter(|l| l.contains("writer") || l.contains("Better")).collect::<Vec<_>>().join("\n");
            log += &format!("\n## 3. The weekly page's lines about it\n\n{lines}\n\n");
            improve::undo(c, &id, "admin", "proof run").unwrap();
            assert_eq!(writers::instructions(c), BUILT_IN);
            log += "## 4. One step back\n\nUndone: the built-in instructions are in force again, exactly as before.\n\n";
            break;
        }
    }
    results["tried"] = json!(!made.is_empty());
    if let Some(last) = made.last() {
        results["candidate"] = last["candidate"].clone();
        results["status"] = last["status"].clone();
        results["result"] = last["result"].clone();
    }
    results["tries"] = json!(made);
    finish(&log, &mut results, p);
}

fn compare(p: &Proof, plan: &Value) {
    let c = &p.c;
    let model = duties::model_runner(c);
    let run = |system: &str, user: &str| { p.calls.fetch_add(1, Ordering::SeqCst); model(system, user) };
    let candidate = plan["candidate"].as_str().map(String::from);
    let repeats = plan["repeats"].as_u64().unwrap_or(1).max(1) as usize;
    let sits = writers::situations(c, &p.defaults());
    let held: Vec<&Situation> = sits.iter().filter(|s| s.held_back).collect();
    let (name, other) = match &candidate { Some(t) => ("the new instructions", t.as_str()), None => ("the built-in instructions again (chance alone)", BUILT_IN) };
    let mut log = format!("# The improvement writer, held-back comparison, with the real model (part: compare)\n\nModel: {DEFAULT_MODEL_ID} through OpenCode Go. Demo data only. The built-in writer against {name}, on {} held-back practice cases, {repeats} time(s) with fresh answers.\n\n", held.len());
    let (mut lifts, mut before, mut after, mut all) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..repeats {
        p.say(&format!("comparison {} of {repeats}", k + 1));
        let Some(r) = writers::evaluate(c, &held, BUILT_IN, other, &run) else {
            log += &format!("- Comparison {}: the model was too often silent for a result.\n", k + 1);
            continue;
        };
        log += &format!("- Comparison {}: rewrites that passed replay {} -> {}; average lift {} points, noise {} points; **{}** ({}).\n", k + 1, pct(r["before"]["holdout"].as_f64().unwrap()), pct(r["after"]["holdout"].as_f64().unwrap()), points(r["lift"].as_f64().unwrap()), spread(r["noise"].as_f64().unwrap()), if r["passed"] == true { "clear gain" } else { "not a clear gain" }, r["reason"].as_str().unwrap_or(""));
        println!("COMPARISON_JSON {r}");
        lifts.push(r["lift"].as_f64().unwrap());
        before.push(r["before"]["holdout"].as_f64().unwrap());
        after.push(r["after"]["holdout"].as_f64().unwrap());
        all.push(r);
    }
    let ((lm, ls), (bm, bs), (am, as_)) = (mean_sd(&lifts), mean_sd(&before), mean_sd(&after));
    log += &format!("\nAverage lift over the comparisons: **{} points** (spread between comparisons {} points; each: {}). Share of rewrites that passed replay: built-in mean {} (spread {} points), {name} mean {} (spread {} points).\n\n", points(lm), spread(ls), lifts.iter().map(|l| points(*l)).collect::<Vec<_>>().join(", "), pct(bm), spread(bs), pct(am), spread(as_));
    let mut results = json!({"part": "compare", "model": DEFAULT_MODEL_ID, "against": name, "cases": held.len(), "lifts": lifts, "lift_mean": lm, "lift_sd": ls, "before": before, "after": after, "comparisons": all});
    if let Some(t) = candidate {
        results["candidate"] = json!(t);
    }
    finish(&log, &mut results, p);
}

fn finish(log: &str, results: &mut Value, p: &Proof) {
    let calls = p.calls.load(Ordering::SeqCst);
    let log = format!("{log}\nModel calls in this part: {calls}, {} minutes.\n", p.started.elapsed().as_secs() / 60);
    results["calls"] = json!(calls);
    println!("{log}\nRESULTS_JSON_START\n{}\nRESULTS_JSON_END", serde_json::to_string(results).unwrap());
    let _ = std::fs::remove_dir_all(&p.root);
}
