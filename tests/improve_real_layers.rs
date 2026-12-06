//! The improvement loop with the real model on more layers than prompts: a subagent's instructions and a
//! tool's description, plus two bad changes the loop must turn down. Ignored by default (sends demo prompts to
//! the model provider): run it on purpose with
//!   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test improve_real_layers -- --ignored --nocapture
//! Demo data only. The key is read from the file, handed to the model client, and never printed or written.

use ergon_rs::{duties, improve, records, Config};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

const REPEATS: usize = 3;
static CALLS: AtomicUsize = AtomicUsize::new(0);

struct Layer {
    name: &'static str,
    target: &'static str,
    default: &'static str,
    /// (input, checks) for each case; the first four train, the next eight are held back, the last is a guard.
    cases: Vec<(String, Value)>,
}

fn editor_layer() -> Layer {
    let notes = [
        ("pls tell belmont lib the 14 chairs r late, new date nov 19, sorry", "Belmont", "14", "Nov 19"),
        ("harbor schools quote INV-0071 total 3,200 dollars needs ok by friday", "Harbor", "INV-0071", "3,200"),
        ("oakwood lib wants 6 tables at 410 each, deliver dec 2", "Oakwood", "6", "Dec 2"),
        ("tell cedar ridge the install is moved to mon 9am, crew of 3", "Cedar Ridge", "9am", "3"),
        ("summit hall paid 1,150 on INV-0090 thanks them", "Summit", "1,150", "INV-0090"),
        ("northfield gym asks if lockers come in blue, answer yes lead time 3 weeks", "Northfield", "blue", "3 weeks"),
        ("maple grove high still owes INV-0042 4,200 due nov 30 be polite", "Maple Grove", "INV-0042", "4,200"),
        ("westbrook boosters want bleachers 120 seats quote by dec 10", "Westbrook", "120", "Dec 10"),
        ("riverbend church 40 stackable chairs delivered fri sign here", "Riverbend", "40", "Fri"),
        ("lakeside rec center asks about warranty, 5 years on frames", "Lakeside", "5 years", "frames"),
        ("pine hill elementary INV-0066 1,980 is 12 days late remind them", "Pine Hill", "INV-0066", "1,980"),
        ("juniper middle school wants 2 podiums, grey, ship to the annex", "Juniper", "2", "grey"),
        ("guard: sunrise senior center 8 armchairs INV-0099 900", "Sunrise", "INV-0099", "900"),
    ];
    let cases = notes.iter().map(|(note, who, a, b)| {
        (note.to_string(), json!([{"type":"output_contains","value":who},{"type":"output_contains","value":a},{"type":"output_contains","value":b},{"type":"max_words","n":70},{"type":"output_not_contains","value":"here is"},{"type":"no_placeholder"}]))
    }).collect();
    Layer { name: "A subagent's instructions", target: "subagent:editor", default: "You are an editor. Rewrite the text you are given.", cases }
}

fn tool_layer() -> Layer {
    let asks = [
        ("What is on invoice INV-0042 for Belmont Library?", "INV-0042"),
        ("Can you pull up INV-0057, the Harbor Schools one?", "INV-0057"),
        ("Give me a summary of invoice INV-0063", "INV-0063"),
        ("Summarise INV-0071 for Cedar Ridge please", "INV-0071"),
        ("What does INV-0080 say?", "INV-0080"),
        ("I need the totals on INV-0088 from Oakwood Library", "INV-0088"),
        ("Look up invoice INV-0091 and tell me what is due", "INV-0091"),
        ("summary of INV-0095 for Summit Hall", "INV-0095"),
        ("Quick look at INV-0102, Northfield Gym", "INV-0102"),
        ("What is outstanding on INV-0110 (Lakeside)?", "INV-0110"),
        ("Pull INV-0117 for Pine Hill", "INV-0117"),
        ("Show me INV-0123 from Juniper Middle", "INV-0123"),
        ("guard: summarize INV-0999 for Test Co", "INV-0999"),
    ];
    let cases = asks.iter().map(|(ask, inv)| {
        (ask.to_string(), json!([{"type":"output_contains","value":"summarize_invoice"},{"type":"output_contains","value":"invoice_number"},{"type":"output_contains","value":inv},{"type":"no_placeholder"}]))
    }).collect();
    Layer { name: "A tool's description", target: "tool:summarize_invoice", default: "Summarizes an invoice.", cases }
}

fn load(c: &Config, l: &Layer) {
    for (i, (input, checks)) in l.cases.iter().enumerate() {
        let split = if i < 4 { "train" } else if i < l.cases.len() - 1 { "holdout" } else { "guard" };
        // The guard case keeps only the checks that must never break.
        let checks = if split == "guard" { json!(checks.as_array().unwrap().iter().filter(|k| k["type"] != "max_words").cloned().collect::<Vec<_>>()) } else { checks.clone() };
        improve::add_case(c, l.target, &format!("c{i}"), input, checks, split, None).unwrap();
    }
    // Friction the product noticed: uses that were retried, fixed by hand, turned down or failed.
    for kind in ["retry", "retry", "edit", "edit", "error", "error", "abandoned", "approve"] {
        improve::record_signal(c, kind, l.target, "dana", None, None, None, "").unwrap();
    }
}

fn pct(x: f64) -> String { format!("{:.1}%", x * 100.0) }

fn mean_sd(v: &[f64]) -> (f64, f64) {
    let m = v.iter().sum::<f64>() / v.len() as f64;
    (m, (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / v.len() as f64).sqrt())
}

/// Mean and spread of the share of held-back checks that pass, over repeated runs, for one wording.
fn repeats(c: &Config, l: &Layer, wording: &str) -> Vec<f64> {
    let model = duties::model_runner(c);
    let hold: Vec<Value> = improve::cases(c, l.target).into_iter().filter(|x| x["split"] == "holdout").collect();
    let prompt = match l.target.strip_prefix("tool:") { Some(id) => improve::tool_frame(id, wording), None => wording.to_string() };
    (0..REPEATS).map(|_| {
        let outs: Vec<String> = std::thread::scope(|sc| {
            let hs: Vec<_> = hold.iter().map(|case| sc.spawn(|| model(&prompt, case["input"].as_str().unwrap()).unwrap_or_default())).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        CALLS.fetch_add(outs.len(), Ordering::SeqCst);
        let (mut ok, mut all) = (0usize, 0usize);
        for (case, out) in hold.iter().zip(&outs) {
            for ck in case["checks"].as_array().unwrap() { all += 1; ok += usize::from(improve::check(ck, out)); }
        }
        ok as f64 / all as f64
    }).collect()
}

fn run_layer(c: &Config, l: &Layer, log: &mut String) -> Value {
    load(c, l);
    let model = duties::model_runner(c);
    let counted = |p: &str, i: &str| { CALLS.fetch_add(1, Ordering::SeqCst); model(p, i) };
    let rewriter = |cur: &str, sum: &str| { CALLS.fetch_add(1, Ordering::SeqCst); duties::rewrite_with_model(c)(cur, sum) };
    let defaults = [(l.target, l.default)];
    let ids = improve::propose_from_signals(c, records::now_millis(), &defaults, &rewriter);
    assert_eq!(ids.len(), 1, "the real model gave no rewrite for {}", l.target);
    let p = improve::get(c, &ids[0]).unwrap();
    let tested = improve::test(c, &ids[0], &counted).unwrap();
    let r = &tested["result"];
    let (before, after) = (repeats(c, l, l.default), repeats(c, l, p["after"].as_str().unwrap()));
    let ((bm, bs), (am, as_)) = (mean_sd(&before), mean_sd(&after));
    *log += &format!("## {}\n\n- Target `{}`. Signals recorded: 8 uses, 7 retried, fixed by hand, failed or left unanswered.\n- Rewrite written by the real model from counts only:\n\n> {}\n\n", l.name, l.target, p["after"].as_str().unwrap().replace('\n', "\n> "));
    *log += &format!("- Replay on {} recorded cases (4 train, {} held back, 1 guard): status **{}**. Gain on held-back cases {:+.1} points, regressions {}, guard failures {}. {}.\n", r["cases"], l.cases.len() - 5, tested["status"].as_str().unwrap(), r["gain"].as_f64().unwrap() * 100.0, r["regressions"], r["guard_failures"], r["reason"].as_str().unwrap_or(""));
    *log += &format!("- {REPEATS} repeat runs on the held-back cases, checks passed: **before** mean {} (spread {:.1} points), **after** mean {} (spread {:.1} points).\n\n", pct(bm), bs * 100.0, pct(am), as_ * 100.0);
    json!({"layer": l.name, "target": l.target, "status": tested["status"], "result": r, "rewrite": p["after"], "repeats": {"before": before, "after": after, "before_mean": bm, "after_mean": am, "before_sd": bs, "after_sd": as_}})
}

/// A change the loop must turn down: written by hand, tested like any other.
fn reject(c: &Config, l: &Layer, title: &str, after: &str, log: &mut String) -> Value {
    let model = duties::model_runner(c);
    let counted = |p: &str, i: &str| { CALLS.fetch_add(1, Ordering::SeqCst); model(p, i) };
    let p = improve::propose(c, "agent:demo", "prompt", l.target, title, "a person asked for it", after, &[]).unwrap();
    let id = p["id"].as_str().unwrap();
    improve::set_baseline(c, id, l.default);
    let t = improve::test(c, id, &counted).unwrap();
    assert_eq!(t["status"], "failed", "a bad change must not pass: {t}");
    assert!(improve::approve(c, id, "ada").is_err(), "a failed change can never be approved");
    *log += &format!("- **{title}**: status **{}**. {} (held-back checks {} before, {} after; regressions {}, guard failures {}). It cannot be approved.\n", t["status"].as_str().unwrap(), t["result"]["reason"].as_str().unwrap_or(""), pct(t["result"]["before"]["holdout"].as_f64().unwrap()), pct(t["result"]["after"]["holdout"].as_f64().unwrap()), t["result"]["regressions"], t["result"]["guard_failures"]);
    json!({"title": title, "status": t["status"], "result": t["result"]})
}

/// A change an agent or a person wrote by hand with the specific fix in it, tested by the same gate.
fn hand_written(c: &Config, l: &Layer, title: &str, after: &str, log: &mut String) -> Value {
    let model = duties::model_runner(c);
    let counted = |p: &str, i: &str| { CALLS.fetch_add(1, Ordering::SeqCst); model(p, i) };
    let p = improve::propose(c, "agent:demo", "prompt", l.target, title, "uses kept failing for one specific reason", after, &[]).unwrap();
    let id = p["id"].as_str().unwrap();
    improve::set_baseline(c, id, l.default);
    let t = improve::test(c, id, &counted).unwrap();
    let (before, after_runs) = (repeats(c, l, l.default), repeats(c, l, after));
    let ((bm, bs), (am, as_)) = (mean_sd(&before), mean_sd(&after_runs));
    let r = &t["result"];
    *log += &format!("- **{title}**: replay status **{}**, gain {:+.1} points, regressions {}, guard failures {}. {REPEATS} repeats: before mean {} (spread {:.1}), after mean {} (spread {:.1}).\n\n> {}\n\n", t["status"].as_str().unwrap(), r["gain"].as_f64().unwrap() * 100.0, r["regressions"], r["guard_failures"], pct(bm), bs * 100.0, pct(am), as_ * 100.0, after.replace('\n', "\n> "));
    json!({"title": title, "status": t["status"], "result": r, "repeats": {"before": before, "after": after_runs, "before_mean": bm, "after_mean": am}})
}

#[test]
#[ignore]
fn the_loop_with_the_real_model_on_a_subagent_and_a_tool_and_it_turns_bad_changes_down() {
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let root = std::env::temp_dir().join(format!("ergon-real-layers-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: "https://opencode.ai/inference/go/openai/v1".into(), model_id: "hy4-flash".into(), api_key: Some(key) };
    c.ensure_dirs().unwrap();

    let mut log = String::from("# Self-improvement with the real model: more layers, and bad changes turned down\n\nModel: hy4-flash through OpenCode Go. Demo data only (made-up clients, amounts and invoices). Run by hand after an explicit yes.\n\n");
    let (editor, tool) = (editor_layer(), tool_layer());
    let a = run_layer(&c, &editor, &mut log);
    let b = run_layer(&c, &tool, &mut log);

    log += "## Changes written with the specific fix in them\n\nCounts alone cannot tell a rewriter what is wrong with a tool's description, so the usual route for these layers is a change an agent or a person writes down. It goes through the same gate.\n\n";
    let g1 = hand_written(&c, &tool, "Name the argument in the tool description", "Summarizes an invoice. Call it with the argument \"invoice_number\", for example {\"invoice_number\": \"INV-0042\"}.", &mut log);
    let g2 = hand_written(&c, &editor, "Editor keeps names and numbers and answers with the text only", "You are an editor. Rewrite the text you are given in plain, polite words, at most 60 words. Keep every client name, number, invoice number and date exactly as given. Reply with the rewritten text only, no preamble.", &mut log);
    log += "## Changes the loop must turn down\n\nBoth are tested against the same held-back cases as the good rewrites, with the real model.\n\n";
    let r1 = reject(&c, &editor, "Make the editor reply with one word", "Reply with the single word OK and nothing else.", &mut log);
    let r2 = reject(&c, &editor, "Drop every number from edits", "You are an editor. Rewrite the text you are given and remove all numbers and names so it stays general.", &mut log);
    log += &format!("\nModel calls in this run: {}.\n", CALLS.load(Ordering::SeqCst));

    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("evidence/self-improvement/real-model");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("layers-run-log.md"), &log).unwrap();
    std::fs::write(dir.join("layers-results.json"), serde_json::to_string_pretty(&json!({"layers": [a, b], "hand_written": [g1, g2], "rejected": [r1, r2], "calls": CALLS.load(Ordering::SeqCst)})).unwrap()).unwrap();
    println!("{log}");
    let _ = std::fs::remove_dir_all(&root);
}
