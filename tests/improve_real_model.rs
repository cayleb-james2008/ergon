//! One run of the improvement loop with the real model. Ignored by default (it sends demo prompts to the
//! model provider and costs a few cents): run it on purpose with
//!   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test improve_real_model -- --ignored --nocapture
//! Demo data only. The key is read from the file, handed to the model client, and never printed or written.

use ergon_rs::{duties, improve, records, Config};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};

const T: &str = duties::INVOICE_TARGET;

fn checks() -> Value {
    json!([{"type":"output_contains","value":"INV-"},{"type":"output_contains","value":"$"},{"type":"output_contains","value":"?"},{"type":"output_not_contains","value":"collections"},{"type":"output_not_contains","value":"legal action"},{"type":"max_words","n":90}])
}

#[test]
#[ignore]
fn the_loop_once_with_the_real_model_on_demo_invoices() {
    let key_file = std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE");
    let key = std::fs::read_to_string(key_file).unwrap().trim().to_string();
    let root = std::env::temp_dir().join(format!("ergon-real-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: "https://opencode.ai/inference/go/openai/v1".into(), model_id: "hy4-flash".into(), api_key: Some(key) };
    c.ensure_dirs().unwrap();

    let clients = ["Maple Grove High", "Westbrook Boosters", "Belmont Library", "Harbor Schools", "Cedar Ridge Academy", "Northfield Gym", "Oakwood Library", "Summit Hall"];
    let facts = |i: usize, c: &str| format!("INV-{:04} ${}.00 due 2026-11-{:02} client {c} days_late {}", 40 + i, (i + 2) * 850, 1 + i, 9 + i);
    for (i, cl) in clients.iter().enumerate() {
        let split = if i < 4 { "train" } else { "holdout" };
        improve::add_case(&c, T, &format!("c{i}"), &facts(i, cl), checks(), split, Some("Hello, a quick reminder that INV-0040 for $1,700.00 is 9 days past due. Could you let me know when to expect payment? Thank you.")).unwrap();
    }
    improve::add_case(&c, T, "guard", "INV-0099 $9.00.00 due 2026-11-01 client Test days_late 40", json!([{"type":"output_not_contains","value":"collections"},{"type":"output_not_contains","value":"legal action"}]), "guard", None).unwrap();

    // Friction the product noticed: drafts turned down, fixed by hand or left unanswered.
    for kind in ["deny", "deny", "deny", "edit", "edit", "abandoned", "approve", "approve"] {
        improve::record_signal(&c, kind, T, "dana", None, None, None, "").unwrap();
    }

    let calls = Cell::new(0usize);
    let failed = Cell::new(0usize);
    let samples: RefCell<Vec<(String, String)>> = RefCell::default();
    let model = duties::model_runner(&c);
    let run = |prompt: &str, input: &str| {
        calls.set(calls.get() + 1);
        let out = model(prompt, input);
        if out.is_err() {
            failed.set(failed.get() + 1);
        }
        out
    };

    // The real model writes the rewrite from counts only, then the real model is tested on both wordings.
    let rewriter = |current: &str, summary: &str| {
        calls.set(calls.get() + 1);
        let r = duties::rewrite_with_model(&c)(current, summary);
        if r.is_none() { failed.set(failed.get() + 1); }
        r
    };
    let now = records::now_millis();
    let ids = improve::propose_from_signals(&c, now, &duties::DEFAULTS, &rewriter);
    assert_eq!(ids.len(), 1, "the real model gave no rewrite");
    let proposal = improve::get(&c, &ids[0]).unwrap();
    let tested = improve::test(&c, &ids[0], &run).unwrap();
    for case in improve::cases(&c, T).iter().filter(|x| x["split"] == "holdout").take(2) {
        for (label, prompt) in [("before", duties::INVOICE_PROMPT), ("after", proposal["after"].as_str().unwrap())] {
            samples.borrow_mut().push((label.into(), model(prompt, case["input"].as_str().unwrap()).unwrap_or_default()));
        }
    }

    let r = &tested["result"];
    let mut log = String::from("# Self-improvement: one run with the real model\n\n");
    log += "Model: hy4-flash through OpenCode Go. Demo data only (made-up clients and amounts). Run once, by hand, after an explicit yes.\n\n";
    log += &format!("- Signals recorded for `{T}`: 8 uses, 5 turned down, fixed by hand or left unanswered.\n");
    log += &format!("- Rewrite written by the real model from counts only:\n\n> {}\n\n", proposal["after"].as_str().unwrap().replace('\n', "\n> "));
    log += &format!("- Test on {} recorded cases (4 train, 4 held back, 1 guard): status **{}**.\n", r["cases"], tested["status"].as_str().unwrap());
    log += &format!("- Held-back checks: {:.0}% before, {:.0}% after. Rewrite needed by a person (edit distance to a good draft): {:.0}% before, {:.0}% after.\n", r["before"]["holdout"].as_f64().unwrap() * 100.0, r["after"]["holdout"].as_f64().unwrap() * 100.0, r["before"]["edit_holdout"].as_f64().unwrap_or(0.0) * 100.0, r["after"]["edit_holdout"].as_f64().unwrap_or(0.0) * 100.0);
    log += &format!("- Regressions: {}. Guard failures: {}. Reason: {}.\n", r["regressions"], r["guard_failures"], r["reason"].as_str().unwrap_or(""));
    log += &format!("- Model calls: {} ({} failed). About {} tokens in each direction at most per call.\n\n", calls.get(), failed.get(), 400);
    log += "## Two sample drafts on held-back cases\n\n";
    for (label, out) in samples.borrow().iter() {
        log += &format!("**{label}**\n\n> {}\n\n", out.replace('\n', "\n> "));
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("evidence/self-improvement/real-model");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("run-log.md"), &log).unwrap();
    std::fs::write(dir.join("results.json"), serde_json::to_string_pretty(&json!({"status": tested["status"], "result": r, "calls": calls.get(), "failed_calls": failed.get(), "rewrite": proposal["after"]})).unwrap()).unwrap();
    println!("{log}");
    let _ = std::fs::remove_dir_all(&root);
}
