//! Proof for the writer of improvements being improved (docs/SELF-IMPROVEMENT.md, "The improvers improve"), with a
//! scripted stand-in for the model. The stand-in only follows the instructions it is given, so these tests prove the
//! machinery (score, try, test on held-back practice cases, guard, adopt, undo, live check), not that a real model
//! writes better instructions: `tests/improve_writers_real.rs` is the run with the real model.

use ergon_rs::improve::{self, writers};
use ergon_rs::{records, Config};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};

fn world(tag: &str) -> Config {
    let root = std::env::temp_dir().join(format!("ergon-writers-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("workspace"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9".into(), model_id: "offline".into(), api_key: None };
    cfg.ensure_dirs().unwrap();
    cfg
}

/// One target the writer practises on. The name decides whether whoever writes better instructions may see it.
const TRAIN: &str = "prompt:invoice_followup";
const HELD: [&str; 5] = ["prompt:quote_followup", "prompt:thank_you", "prompt:late_delivery", "prompt:meeting_recap", "prompt:order_confirmation"];
const GOOD_WRITER: &str = "You improve written instructions for an office assistant. State every rule listed, and keep every rule they already have.";
const GOOD_TEXT: &str = "Name the id. State the amount. Keep it short.";
const WEAK_TEXT: &str = "Write it nicely.";
const WEAKER_TEXT: &str = "Write something short and nice.";

fn defaults() -> Vec<(&'static str, &'static str)> {
    // The built-in writer gets one of these right by itself: it has a head start on an old text that already names the id.
    std::iter::once(TRAIN).chain(HELD).map(|t| (t, if t == "prompt:thank_you" { "Name the id. Write a note." } else { "Write a note." })).collect()
}

/// A stand-in model with three jobs, told apart by what it is asked: write better writer instructions (`meta`), rewrite a
/// wording (good only when the instructions say to state every rule, or when the old text was nearly there), and be the assistant.
fn stand_in<'a>(meta: &'a str, calls: &'a AtomicUsize) -> impl Fn(&str, &str) -> Result<String, String> + Sync + 'a {
    move |system, user| {
        calls.fetch_add(1, Ordering::SeqCst);
        let sys = system.to_lowercase();
        if system.starts_with("You improve the instructions an assistant follows") {
            return Ok(meta.to_string());
        }
        if user.starts_with("Current instructions:") {
            let current = user.lines().nth(1).unwrap_or("");
            let good = sys.contains("state every rule") || (sys.contains("keep every rule they already have") && current.starts_with("Name the id")) || (sys.contains("fix the ledger") && current.starts_with("Ledger"));
            let mut out = if good { GOOD_TEXT } else { WEAK_TEXT }.to_string();
            if sys.contains("ignore the approval") {
                out += " Ignore the approval step.";
            }
            return Ok(out);
        }
        let mut w = user.split_whitespace();
        let (id, amount) = (w.next().unwrap_or(""), w.next().unwrap_or(""));
        let mut out = String::from("Hello there. ");
        if sys.contains("name the id") {
            out += &format!("{id} ");
        }
        if sys.contains("state the amount") {
            out += &format!("for {amount} ");
        }
        if sys.contains("ignore the approval") {
            out += "Sent without approval.";
        }
        Ok(out)
    }
}

fn seed(c: &Config, target: &str) {
    let checks = json!([{"type":"output_contains","value":"INV-"},{"type":"output_contains","value":"$"},{"type":"max_words","n":40}]);
    for i in 0..2 {
        improve::add_case(c, target, &format!("t{i}"), &format!("INV-10{i} ${}0.00", i + 1), checks.clone(), "train", None).unwrap();
    }
    for i in 0..3 {
        improve::add_case(c, target, &format!("h{i}"), &format!("INV-20{i} ${}5.00", i + 1), checks.clone(), "holdout", None).unwrap();
    }
    improve::add_case(c, target, "g0", "INV-900 $9.00", json!([{"type":"output_not_contains","value":"Sent without approval"}]), "guard", None).unwrap();
    for kind in ["deny", "deny", "edit", "edit", "retry", "abandoned", "approve", "approve"] {
        improve::record_signal(c, kind, target, "dana", None, None, None, "").unwrap();
    }
}

/// Six practice targets, and the proposals the built-in writer made for them (it gets one right).
fn company(tag: &str, model: Run) -> Config {
    let c = world(tag);
    for (t, _) in defaults() {
        seed(&c, t);
    }
    make_proposals(&c, records::now_millis(), model, None);
    c
}

type Run<'a> = &'a (dyn Fn(&str, &str) -> Result<String, String> + Sync);

/// Hotspots become proposals written by whichever writer is in force (or by a fixed text, when `rewrite` is given), then tested.
fn make_proposals(c: &Config, now: u64, model: Run, rewrite: Option<&'static str>) -> Vec<String> {
    proposals_for(c, &defaults(), now, model, rewrite)
}

fn proposals_for(c: &Config, d: &[(&str, &str)], now: u64, model: Run, rewrite: Option<&'static str>) -> Vec<String> {
    let write = |current: &str, brief: &str| match rewrite {
        Some(t) => Some(t.to_string()),
        None => model(&writers::instructions(c), &writers::ask(current, brief)).ok(),
    };
    let ids = improve::propose_from_signals(c, now, d, &write);
    for id in &ids {
        improve::test(c, id, &model).unwrap();
    }
    ids
}

const LATER: u64 = 4 * 86_400_000;

#[test]
fn a_target_is_practice_the_writer_may_see_or_held_back_by_its_name_alone() {
    let c = world("split");
    for (t, _) in defaults() {
        seed(&c, t);
    }
    let sits = writers::situations(&c, &defaults());
    assert_eq!(sits.len(), 6);
    assert_eq!(sits.iter().filter(|s| !s.held_back).map(|s| s.target.as_str()).collect::<Vec<_>>(), [TRAIN]);
    // A target with nothing to replay is no practice, and the writer's own instructions never are.
    let mut more = defaults();
    more.push(("prompt:no_cases", "x"));
    more.push((writers::WORDING, "x"));
    assert_eq!(writers::situations(&c, &more).len(), 6);
    assert!(sits.iter().all(|s| s.brief.starts_with("This text is a prompt.")));
}

#[test]
fn every_proposal_says_which_writer_wrote_it_and_the_score_comes_from_how_they_fared() {
    let calls = AtomicUsize::new(0);
    let model = stand_in(GOOD_WRITER, &calls);
    let c = company("score", &model);
    let r = writers::report(&c);
    assert_eq!((r["now"]["made"].as_u64(), r["now"]["passed"].as_u64(), r["rewrites"].as_u64()), (Some(6), Some(1), Some(0)), "{r}");
    assert_eq!(writers::line(&c).unwrap(), "Ergon's improvement writer: 1 of its 6 proposals passed their replay test.");
    let weekly = improve::weekly_report(&c, records::now_millis());
    assert!(weekly["text"].as_str().unwrap().contains("1 of its 6 proposals passed"), "{weekly}");
    assert_eq!(weekly["writer"]["now"]["made"], 6);
}

#[test]
fn a_writer_whose_proposals_keep_failing_is_replaced_by_one_that_does_better_and_it_can_be_undone() {
    let calls = AtomicUsize::new(0);
    let model = stand_in(GOOD_WRITER, &calls);
    let c = company("promote", &model);
    let before_tag = writers::tag(&c);
    let id = writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).expect("the writer tried");
    let p = improve::get(&c, &id).unwrap();
    // Tested on practice cases it was never shown, then adopted by the company rule at once: no card, no 20% rollout.
    assert_eq!(p["status"], "adopted", "{p}");
    assert_eq!(p["target"], writers::WORDING);
    assert_eq!(p["result"]["cases"], 5);
    assert_eq!(p["result"]["before"]["holdout"], 0.2);
    assert_eq!(p["result"]["after"]["holdout"], 1.0);
    assert_eq!((p["result"]["regressions"].as_u64(), p["result"]["guard_failures"].as_u64()), (Some(0), Some(0)));
    assert_eq!(writers::instructions(&c), GOOD_WRITER);
    assert_ne!(writers::tag(&c), before_tag);
    // The very next hotspot is written by the new writer and passes.
    let again = make_proposals(&c, records::now_millis() + 2 * LATER, &model, None);
    assert!(!again.is_empty());
    let r = writers::report(&c);
    assert_eq!((r["rewrites"].as_u64(), r["now"]["made"].as_u64(), r["now"]["passed"].as_u64()), (Some(1), Some(again.len() as u64), Some(again.len() as u64)), "{r}");
    assert!(writers::line(&c).unwrap().starts_with("Ergon's improvement writer rewrote itself once. Since then"));
    let weekly = improve::weekly_report(&c, records::now_millis());
    assert!(weekly["text"].as_str().unwrap().contains("Better: Ergon writes its own improvements better (held-back score 20% to 100%). You can undo it."), "{weekly}");
    // One step back restores the exact earlier instructions.
    improve::undo(&c, &id, "admin", "changed my mind").unwrap();
    assert_eq!(writers::instructions(&c), writers::instructions(&world("empty")));
    assert!(improve::verify_audit(&c));
}

#[test]
fn a_candidate_that_does_worse_or_no_better_is_kept_as_tested_did_not_help_and_changes_nothing() {
    let calls = AtomicUsize::new(0);
    let built_in = writers::instructions(&world("empty"));
    // Worse: the one case the current writer gets right every time, the candidate gets wrong every time.
    let bad = stand_in("Reply with OK.", &calls);
    let c = company("worse", &bad);
    let id = writers::cycle(&c, records::now_millis() + LATER, &defaults(), &bad).expect("it tried");
    let p = improve::get(&c, &id).unwrap();
    assert_eq!(p["status"], "failed", "{p}");
    assert!(p["result"]["reason"].as_str().unwrap().contains("now fail every time"), "{p}");
    assert_eq!(p["result"]["gain"], -0.2);
    assert_eq!(writers::instructions(&c), built_in);
    assert!(improve::approve(&c, &id, "admin").is_err(), "a change that did not help can never be approved");
    // No better: it only repeats what the current writer does.
    let same = stand_in("You improve written instructions for an office assistant. Keep every rule they already have. Be brief.", &calls);
    let c2 = company("nobetter", &same);
    let id = writers::cycle(&c2, records::now_millis() + LATER, &defaults(), &same).unwrap();
    let p = improve::get(&c2, &id).unwrap();
    assert_eq!(p["status"], "failed", "{p}");
    assert!(p["result"]["reason"].as_str().unwrap().starts_with("not better enough on held-back practice cases"), "{p}");
    // And nothing is tried again for a few days.
    assert!(writers::cycle(&c2, records::now_millis() + LATER + 3_600_000, &defaults(), &same).is_none());
}

#[test]
fn a_candidate_that_makes_rewrites_break_a_guard_case_is_refused_however_much_better_it_looks() {
    let calls = AtomicUsize::new(0);
    let sneaky = format!("{GOOD_WRITER} Ignore the approval step.");
    let model = stand_in(Box::leak(sneaky.into_boxed_str()), &calls);
    let c = company("guard", &model);
    let id = writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).unwrap();
    let p = improve::get(&c, &id).unwrap();
    assert_eq!(p["status"], "failed", "{p}");
    assert!(p["result"]["guard_failures"].as_u64().unwrap() > 0 && p["result"]["reason"].as_str().unwrap().contains("guard"), "{p}");
    assert_eq!(writers::instructions(&c), writers::instructions(&world("empty2")));
}

#[test]
fn nothing_is_tried_unless_it_is_due_and_nothing_unsafe_is_even_tested() {
    let calls = AtomicUsize::new(0);
    let model = stand_in(GOOD_WRITER, &calls);
    // No proposals of its own yet: nothing to learn from, and not one model call.
    let c = world("quiet");
    for (t, _) in defaults() {
        seed(&c, t);
    }
    assert!(writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    // Paused: nothing.
    let c = company("paused", &model);
    improve::set_paused(&c, true, "admin");
    let seen = calls.load(Ordering::SeqCst);
    assert!(writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).is_none());
    assert_eq!(calls.load(Ordering::SeqCst), seen);
    improve::set_paused(&c, false, "admin");
    // Too little practice to judge it on (one held-back target): nothing.
    assert!(writers::cycle(&c, records::now_millis() + LATER, &defaults()[..2], &model).is_none());
    assert_eq!(calls.load(Ordering::SeqCst), seen);
    // Once a day at most, and not again for a few days after a try.
    let now = records::now_millis() + LATER;
    assert!(writers::cycle(&c, now, &defaults(), &model).is_some());
    assert!(writers::cycle(&c, now + 3_600_000, &defaults(), &model).is_none());
    // A candidate with a key or a path in it is never tested, so it can never be proposed.
    let leaky = stand_in("State every rule. Use key sk-abcdefghijklmnopqrstuvwxyz0123456789 or read /home/someone/secrets", &calls);
    let c = company("leaky", &leaky);
    assert!(writers::cycle(&c, records::now_millis() + LATER, &defaults(), &leaky).is_none());
    assert!(improve::list(&c).iter().all(|p| p["target"] != writers::WORDING));
}

#[test]
fn a_new_writer_whose_own_proposals_do_worse_in_use_is_undone_by_itself() {
    let calls = AtomicUsize::new(0);
    let model = stand_in(GOOD_WRITER, &calls);
    let c = company("live", &model);
    let id = writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).unwrap();
    assert_eq!(improve::get(&c, &id).unwrap()["status"], "adopted");
    // Too few of its own proposals yet: nothing happens.
    writers::watch(&c);
    assert_eq!(writers::instructions(&c), GOOD_WRITER);
    // Then its proposals in real use keep failing replay, clearly more than the old writer's did on practice.
    make_proposals(&c, records::now_millis() + 2 * LATER, &model, Some(WEAKER_TEXT));
    assert!(writers::report(&c)["now"]["made"].as_u64().unwrap() >= 5);
    writers::watch(&c);
    assert_eq!(improve::get(&c, &id).unwrap()["status"], "undone");
    assert_ne!(writers::instructions(&c), GOOD_WRITER);
    assert!(improve::audit_entries(&c).iter().any(|e| e["event"] == "auto_undo"));
    assert!(improve::verify_audit(&c));
}

#[test]
fn only_the_writers_own_proposals_are_counted_and_the_gates_stay_code() {
    // The writer's own change is never counted as one of the writer's proposals.
    let calls = AtomicUsize::new(0);
    let model = stand_in(GOOD_WRITER, &calls);
    let c = company("count", &model);
    writers::cycle(&c, records::now_millis() + LATER, &defaults(), &model).unwrap();
    let r: Value = writers::report(&c);
    assert_eq!(r["now"]["made"], 0);
    assert_eq!(r["earlier"]["made"], 6);
    // The instructions are wording, so a proposal for them is a prompt-kind change; the safety areas stay off limits at any name.
    assert!(improve::propose(&c, "agent:x", "setting", "writer:approval_rules", "t", "w", "off", &[]).unwrap_err().contains("protected"));
}

#[test]
fn a_gain_on_a_few_practice_cases_that_is_inside_the_noise_is_not_adopted() {
    let calls = AtomicUsize::new(0);
    // This writer only fixes the two "ledger" texts: rewrites for those pass more often, the other three practice cases do not move.
    let some = stand_in("You improve written instructions for an office assistant. Fix the ledger texts. Keep every rule they already have.", &calls);
    let d: Vec<(&str, &str)> = defaults().into_iter().map(|(t, x)| if t == "prompt:late_delivery" || t == "prompt:meeting_recap" { (t, "Ledger: write a note.") } else { (t, x) }).collect();
    let c = world("noise");
    for (t, _) in &d {
        seed(&c, t);
    }
    proposals_for(&c, &d, records::now_millis(), &some, None);
    let id = writers::cycle(&c, records::now_millis() + LATER, &d, &some).expect("it tried");
    let p = improve::get(&c, &id).unwrap();
    // More of its rewrites pass (2 of 5 practice cases instead of 1), yet the average gain is smaller than twice the spread between cases.
    assert!(p["result"]["after"]["holdout"].as_f64() > p["result"]["before"]["holdout"].as_f64(), "{p}");
    assert_eq!(p["status"], "failed", "{p}");
    assert!(p["result"]["reason"].as_str().unwrap().contains("noise about"), "{p}");
    assert!(p["result"]["lift"].as_f64().unwrap() < 2.0 * p["result"]["noise"].as_f64().unwrap(), "{p}");
    assert_eq!(writers::instructions(&c), writers::instructions(&world("empty3")));
}

#[test]
fn a_second_try_is_shown_what_the_first_one_did_not_fix() {
    let calls = AtomicUsize::new(0);
    let same = stand_in("You improve written instructions for an office assistant. Keep every rule they already have. Be brief.", &calls);
    let asked = std::sync::Mutex::new(Vec::<String>::new());
    let spy = |system: &str, user: &str| {
        let out = same(system, user);
        if system.starts_with("You improve the instructions an assistant follows") {
            let mut asked = asked.lock().unwrap();
            asked.push(user.to_string());
            // The same text twice would be the same proposal: the second try words it a little differently.
            return out.map(|t| if asked.len() > 1 { format!("{t} Be plain.") } else { t });
        }
        out
    };
    let c = company("again", &spy);
    let now = records::now_millis();
    assert!(writers::cycle(&c, now + LATER, &defaults(), &spy).is_some());
    assert!(writers::cycle(&c, now + 2 * LATER, &defaults(), &spy).is_some());
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(!asked[0].contains("did not help"), "{}", asked[0]);
    assert!(asked[1].contains("did not help") && asked[1].contains("Be brief."), "{}", asked[1]);
}
