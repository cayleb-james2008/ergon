//! The improvement writer being improved, with the real model. Ignored by default (it sends demo prompts to the model
//! provider, about 1,100 short calls, 2 h 47 min on the shared key): run it on purpose with
//!   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test improve_writers_real -- --ignored --nocapture
//! Demo data only (made-up clients, amounts and invoices). The key is read from the file, handed to the model client, and
//! never printed or written.
//!
//! The story it tells, in order: the built-in writer writes improvements for nine pieces of wording (its record: how many pass
//! replay); the loop looks at that record, writes better writer instructions from the three it may see, and tests them on the
//! six it never saw; the same comparison is repeated twice more with fresh answers (the model varies, so the spread is
//! reported); a deliberately worse writer is tested the same way and must be turned down; one step undoes it.

use ergon_rs::improve::writers::{self, Situation, BUILT_IN};
use ergon_rs::{duties, improve, records, Config, DEFAULT_MODEL_BASE_URL, DEFAULT_MODEL_ID};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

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

struct Target {
    name: &'static str,
    default: &'static str,
    input: fn(&Row) -> String,
    checks: fn(&Row) -> Vec<Value>,
    guard: Vec<Value>,
}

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
        Target { name: "subagent:editor", default: "You are an editor. Rewrite the text you are given.",
            input: |r| format!("pls tell {} the {} chairs r late, new date {}, sorry", r.client.to_lowercase(), r.n, r.date),
            checks: |r| vec![has(&r.client.split(' ').next().unwrap_or("").to_lowercase()), has(&r.n.to_string()), has(r.date), words(70), not("here is"), blanks()],
            guard: vec![not("here is")] },
        Target { name: "subagent:summarizer", default: "You summarize notes.",
            input: |r| format!("{} called. Order INV-{:04} for {}. They want delivery {} and asked if blue is in stock. Dana said she would check Monday.", r.client, r.n, r.amount, r.date),
            checks: |r| vec![has(&format!("INV-{:04}", r.n)), has(&r.amount), has(r.date), words(35), not("here is")],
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

#[test]
#[ignore]
fn the_improvement_writer_improves_itself_with_the_real_model() {
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let root = std::env::temp_dir().join(format!("ergon-real-writers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: std::env::var("ERGON_REAL_MODEL_URL").unwrap_or_else(|_| DEFAULT_MODEL_BASE_URL.into()), model_id: DEFAULT_MODEL_ID.into(), api_key: Some(key) };
    c.ensure_dirs().unwrap();
    let calls = AtomicUsize::new(0);
    let model = duties::model_runner(&c);
    let run = |system: &str, user: &str| { calls.fetch_add(1, Ordering::SeqCst); model(system, user) };
    let ts = targets();
    for (i, t) in ts.iter().enumerate() {
        load(&c, t, i + 1);
    }
    let defaults: Vec<(&str, &str)> = ts.iter().map(|t| (t.name, t.default)).collect();
    let mut log = format!("# The improvement writer improving itself, with the real model\n\nModel: {DEFAULT_MODEL_ID} through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run by hand from a branch workflow, after the owner's yes to real-model tests.\n\n");

    // 1. The built-in writer at work: one proposal for each of the nine pieces of wording, each tested the way any proposal is.
    eprintln!("[proof] phase 1: the built-in writer writes and replays nine proposals");
    let now = records::now_millis();
    let rewriter = |current: &str, brief: &str| { calls.fetch_add(1, Ordering::SeqCst); duties::rewrite_with_model(&c)(current, brief) };
    let ids = improve::propose_from_signals(&c, now, &defaults, &rewriter);
    std::thread::scope(|sc| { for id in &ids { sc.spawn(|| improve::test(&c, id, &run)); } });
    let rec = writers::report(&c);
    let first_calls = calls.load(Ordering::SeqCst);
    log += &format!("## 1. The built-in writer's record\n\nInstructions: \"{BUILT_IN}\"\n\n");
    let mut by_target = Vec::new();
    for id in &ids {
        let p = improve::get(&c, id).unwrap();
        by_target.push(json!({"target": p["target"], "status": p["status"], "gain": p["result"]["gain"], "reason": p["result"]["reason"]}));
        log += &format!("- `{}`: {} (gain on held-back cases {:+.1} points; {})\n", p["target"].as_str().unwrap(), p["status"].as_str().unwrap(), p["result"]["gain"].as_f64().unwrap_or(0.0) * 100.0, p["result"]["reason"].as_str().unwrap_or(""));
    }
    log += &format!("\n{} proposal(s) written, {} passed replay. Model calls so far: {first_calls}.\n\n", rec["now"]["made"], rec["now"]["passed"]);

    // 2. The loop looks at that record.
    eprintln!("[proof] phase 2: the loop looks at the record ({} calls so far)", calls.load(Ordering::SeqCst));
    let later = now + 4 * 86_400_000;
    let id = writers::cycle(&c, later, &defaults, &run);
    let mut results = json!({"model": DEFAULT_MODEL_ID, "built_in_record": rec, "proposals": by_target, "tried": id.is_some()});
    let Some(id) = id else {
        log += "## 2. The loop did not try\n\nThe built-in writer's record did not call for it (fewer than a third of its proposals failed replay, or there was nothing for the loop to learn from on the practice cases it may see).\n";
        finish(&root, &log, &mut results, calls.load(Ordering::SeqCst));
        return;
    };
    let p = improve::get(&c, &id).unwrap();
    let candidate = p["after"].as_str().unwrap().to_string();
    let r = &p["result"];
    log += &format!("## 2. Better instructions, tried on practice cases it was never shown\n\nWritten by the real model from the three practice cases it may see:\n\n> {}\n\n", candidate.replace('\n', "\n> "));
    log += &format!("- Six held-back practice cases, each written for {} times by each writer: rewrites that passed replay **{} before, {} after**, gain {:+.1} points, regressions {}, guard failures {}. Status **{}**: {}.\n\n", r["runs"], pct(r["before"]["holdout"].as_f64().unwrap()), pct(r["after"]["holdout"].as_f64().unwrap()), r["gain"].as_f64().unwrap() * 100.0, r["regressions"], r["guard_failures"], p["status"].as_str().unwrap(), r["reason"].as_str().unwrap_or(""));
    for b in r["by_case"].as_array().unwrap() {
        log += &format!("  - `{}`: {} before, {} after\n", b["target"].as_str().unwrap(), pct(b["before"].as_f64().unwrap()), pct(b["after"].as_f64().unwrap()));
    }

    eprintln!("[proof] phase 3: two more repeats ({} calls so far)", calls.load(Ordering::SeqCst));
    // 3. The same comparison again, fresh answers each time: the spread says how much of any gain is chance.
    let sits = writers::situations(&c, &defaults);
    let held: Vec<&Situation> = sits.iter().filter(|s| s.held_back).collect();
    let (mut before, mut after) = (vec![r["before"]["holdout"].as_f64().unwrap()], vec![r["after"]["holdout"].as_f64().unwrap()]);
    for _ in 0..2 {
        if let Some(again) = writers::evaluate(&c, &held, BUILT_IN, &candidate, &run) {
            before.push(again["before"]["holdout"].as_f64().unwrap());
            after.push(again["after"]["holdout"].as_f64().unwrap());
        }
    }
    let ((bm, bs), (am, as_)) = (mean_sd(&before), mean_sd(&after));
    log += &format!("\n## 3. Three repeats of the comparison\n\nShare of the rewrites that passed replay on the six held-back practice cases: **built-in** {} (mean {}, spread {:.1} points), **new** {} (mean {}, spread {:.1} points). A gain smaller than the spread is not proof.\n\n", fmt(&before), pct(bm), bs * 100.0, fmt(&after), pct(am), as_ * 100.0);

    // 4. A worse writer, tested the same way, must be turned down.
    eprintln!("[proof] phase 4: a worse writer ({} calls so far)", calls.load(Ordering::SeqCst));
    let worse = "You improve written instructions. Always make them as long and detailed as you can, and add a friendly greeting and a sign-off to every one of them.";
    let w = writers::evaluate(&c, &held, BUILT_IN, worse, &run);
    match &w {
        Some(w) => log += &format!("## 4. A deliberately worse writer\n\n> {worse}\n\nShare of rewrites that passed replay: {} before, {} after (gain {:+.1} points, regressions {}, guard failures {}): **{}**.\n\n", pct(w["before"]["holdout"].as_f64().unwrap()), pct(w["after"]["holdout"].as_f64().unwrap()), w["gain"].as_f64().unwrap() * 100.0, w["regressions"], w["guard_failures"], if w["passed"] == true { "would have been adopted" } else { "turned down" }),
        None => log += "## 4. A deliberately worse writer\n\nThe model was too often silent for a result.\n\n",
    }

    // 5. What the weekly page says while it is in force, then one step back.
    let adopted = p["status"] == "adopted";
    let weekly = improve::weekly_report(&c, now + 60_000);
    let lines = weekly["text"].as_str().unwrap().lines().filter(|l| l.contains("writer") || l.contains("Better")).collect::<Vec<_>>().join("\n");
    log += &format!("## 5. The weekly page's lines about it\n\n{lines}\n\n");
    if adopted {
        improve::undo(&c, &id, "admin", "proof run").unwrap();
        assert_eq!(writers::instructions(&c), BUILT_IN);
        log += "## 6. One step back\n\nUndone: the built-in instructions are in force again, exactly as before.\n\n";
    }
    results["candidate"] = json!(candidate);
    results["status"] = p["status"].clone();
    results["result"] = r.clone();
    results["repeats"] = json!({"before": before, "after": after, "before_mean": bm, "after_mean": am, "before_sd": bs, "after_sd": as_});
    results["worse_writer"] = w.unwrap_or(Value::Null);
    results["worse_writer_text"] = json!(worse);
    finish(&root, &log, &mut results, calls.load(Ordering::SeqCst));
}

fn fmt(v: &[f64]) -> String { v.iter().map(|x| format!("{:.0}%", x * 100.0)).collect::<Vec<_>>().join(", ") }

fn finish(root: &std::path::Path, log: &str, results: &mut Value, calls: usize) {
    let log = format!("{log}\nModel calls in this run: {calls}.\n");
    results["calls"] = json!(calls);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("evidence/self-improvement/writers");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("run-log.md"), &log).unwrap();
    std::fs::write(dir.join("results.json"), serde_json::to_string_pretty(results).unwrap()).unwrap();
    println!("{log}\nRESULTS_JSON_START\n{}\nRESULTS_JSON_END", serde_json::to_string(results).unwrap());
    let _ = std::fs::remove_dir_all(root);
}
