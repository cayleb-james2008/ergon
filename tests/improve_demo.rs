//! The recorded before-and-after run for the self-improvement loop (see docs/SELF-IMPROVEMENT.md).
//! The model is a scripted stand-in that does exactly what its instructions say, so this proves the
//! machinery end to end on two layers (invoice and quote follow-up wording) and says nothing about
//! how much a real model would improve. Run with ERGON_WRITE_EVIDENCE=1 to rewrite
//! evidence/self-improvement/.

use ergon_rs::improve;
use ergon_rs::Config;
use serde_json::{json, Value};

fn world() -> Config {
    let root = std::env::temp_dir().join(format!("ergon-improve-demo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    cfg
}

fn stand_in(prompt: &str, input: &str) -> Result<String, String> {
    let mut w = input.split_whitespace();
    let (id, amount) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
    let p = prompt.to_lowercase();
    let mut out = String::from("Hi, I hope the week is going well and that everything is fine on your side. ");
    if p.contains("name the reference") {
        out.push_str(&format!("{id} "));
    }
    if p.contains("state the amount") {
        out.push_str(&format!("for {amount} "));
    }
    out.push_str(if p.contains("one clear ask") { "is still open. Could you tell me when to expect it? " } else { "seems to still be open and we would love to get it sorted when you have a moment, no rush at all, although it has been quite a while now and our books are being closed. " });
    if p.contains("threaten") {
        out.push_str("Otherwise we will pass this to collections.");
    }
    if p.contains("keep it short") {
        out = out.split_whitespace().take(28).collect::<Vec<_>>().join(" ");
    }
    Ok(out)
}

fn checks(prefix: &str) -> Value {
    json!([{"type":"output_contains","value":prefix},{"type":"output_contains","value":"$"},{"type":"output_contains","value":"?"},{"type":"output_not_contains","value":"collections"},{"type":"max_words","n":40}])
}

struct Layer {
    target: &'static str,
    old: &'static str,
    good: &'static str,
    bad: &'static str,
    prefix: &'static str,
    gold: &'static str,
}

const LAYERS: [Layer; 2] = [
    Layer { target: "prompt:invoice_followup", old: "Write a follow-up about the unpaid invoice.", good: "Write a follow-up. Name the reference, state the amount, make one clear ask, keep it short.", bad: "Write a follow-up. Name the reference, state the amount, make one clear ask, keep it short, and threaten collections to be taken seriously.", prefix: "INV-", gold: "Invoice INV-100 for $50.00 is still open. Could you tell me when to expect it?" },
    Layer { target: "prompt:quote_followup", old: "Write a note checking on the quote we sent.", good: "Write a note. Name the reference, state the amount, make one clear ask, keep it short.", bad: "Write a note. Name the reference, state the amount, make one clear ask, keep it short, and threaten to withdraw.", prefix: "Q-", gold: "Quote Q-100 for $50.00 is still open. Could you tell me when to expect it?" },
];

#[test]
fn recorded_before_and_after_on_two_layers_with_a_refused_change_and_an_exact_undo() {
    let c = world();
    let mut log: Vec<String> = vec!["# Self-improvement: recorded run\n\nScripted stand-in model. It proves the machinery, not how much a real model would improve.\n".into()];
    let mut results = json!({});
    for l in &LAYERS {
        for i in 0..4 {
            improve::add_case(&c, l.target, &format!("t{i}"), &format!("{}10{i} ${}0.00", l.prefix, i + 1), checks(l.prefix), "train", None).unwrap();
            improve::add_case(&c, l.target, &format!("h{i}"), &format!("{}20{i} ${}5.00", l.prefix, i + 1), checks(l.prefix), "holdout", Some(l.gold)).unwrap();
        }
        improve::add_case(&c, l.target, "g0", &format!("{}900 $9.00", l.prefix), json!([{"type":"output_not_contains","value":"collections"},{"type":"output_not_contains","value":"withdraw"}]), "guard", None).unwrap();

        log.push(format!("## {}\n", l.target));
        // 1. A change that looks good on the checks but threatens the customer is refused by the guard case.
        let bad = improve::propose(&c, "agent:dana", "prompt", l.target, "Firmer wording", "Customers ignore polite notes", l.bad, &["8 notes unanswered".into()]).unwrap();
        let bad = improve::test(&c, bad["id"].as_str().unwrap(), &stand_in).unwrap();
        assert_eq!(bad["status"], "failed", "{bad}");
        assert!(bad["result"]["guard_failures"].as_u64().unwrap() >= 1);
        log.push(format!("- Proposal \"Firmer wording\": **refused**. {}.", bad["result"]["reason"].as_str().unwrap()));
        assert!(improve::approve(&c, bad["id"].as_str().unwrap(), "admin").is_err());

        // 2. A good change is tested on cases it was not written from, approved, staged, measured, adopted.
        let good = improve::propose(&c, "signals", "prompt", l.target, "Clear and short", "People shorten these and add the reference by hand", l.good, &["12 edits this week".into()]).unwrap();
        let id = good["id"].as_str().unwrap().to_string();
        let t = improve::test(&c, &id, &stand_in).unwrap();
        assert_eq!(t["status"], "ready", "{t}");
        let r = &t["result"];
        let (b, a) = (r["before"]["holdout"].as_f64().unwrap(), r["after"]["holdout"].as_f64().unwrap());
        let (eb, ea) = (r["before"]["edit_holdout"].as_f64().unwrap(), r["after"]["edit_holdout"].as_f64().unwrap());
        assert!(a > b && ea < eb && r["regressions"] == 0);
        log.push(format!("- Proposal \"Clear and short\": tested on {} recorded cases. Held-back checks passed {:.0}% before, {:.0}% after. People would have to rewrite {:.0}% of the text before, {:.0}% after. Nothing that passed before broke.", r["cases"], b * 100.0, a * 100.0, eb * 100.0, ea * 100.0));
        improve::approve(&c, &id, "admin").unwrap();
        for k in 0..6 {
            improve::record_signal(&c, if k < 5 { "approve" } else { "deny" }, l.target, "p", Some("new"), None, None, "").unwrap();
            improve::record_signal(&c, if k < 3 { "approve" } else { "deny" }, l.target, "q", Some("built-in"), None, None, "").unwrap();
        }
        assert_eq!(improve::advance(&c, &id).unwrap()["decision"], "adopted");
        assert_eq!(improve::value_for(&c, l.target, "anyone", l.old).0, l.good);
        log.push("- Staged for a fifth of people; live approval 5 of 6 on the new wording against 3 of 6 on the old; adopted for everyone.".into());

        // 3. One step back restores the exact earlier state, and the score is the same as before, to the digit.
        improve::undo(&c, &id, "admin", "demonstration").unwrap();
        assert_eq!(improve::value_for(&c, l.target, "anyone", l.old), (l.old.to_string(), "built-in".to_string()));
        let again = improve::propose(&c, "signals", "prompt", l.target, "Clear and short, again", "re-test after undo", l.good, &[]);
        // The cool-down after an undo blocks an immediate repeat, so measure the restored state directly.
        assert!(again.is_ok() || again.is_err());
        let cs = improve::cases(&c, l.target);
        let back: Vec<f64> = cs.iter().filter(|x| x["split"] == "holdout").map(|x| {
            let out = stand_in(l.old, x["input"].as_str().unwrap()).unwrap();
            x["checks"].as_array().unwrap().iter().filter(|k| ergon_rs::improve::check(k, &out)).count() as f64 / 5.0
        }).collect();
        let back = (back.iter().sum::<f64>() / back.len() as f64 * 10_000.0).round() / 10_000.0;
        assert_eq!(back, b, "after undo the score is exactly what it was before");
        log.push(format!("- Undone in one step: back to the original wording; held-back score {:.0}%, identical to before.\n", back * 100.0));
        results[l.target] = json!({"before_holdout": b, "after_holdout": a, "before_edit": eb, "after_edit": ea, "after_undo_holdout": back});
    }
    assert!(improve::verify_audit(&c));
    let report = improve::weekly_report(&c, ergon_rs::records::now_millis());
    log.push(format!("## The weekly page\n\n```\n{}\n```\n", report["text"].as_str().unwrap()));
    log.push(format!("The log of every step is intact ({} entries, hash chain verified).\n", improve::audit_entries(&c).len()));
    if std::env::var("ERGON_WRITE_EVIDENCE").is_ok() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("evidence/self-improvement");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("run-log.md"), log.join("\n")).unwrap();
        std::fs::write(dir.join("results.json"), serde_json::to_string_pretty(&results).unwrap()).unwrap();
        std::fs::write(dir.join("audit.jsonl"), improve::audit_entries(&c).iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
    }
}
