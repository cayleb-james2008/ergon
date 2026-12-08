//! The fixer's own instructions get the same treatment as the writer of improvements (docs/SELF-IMPROVEMENT.md, "The improvers
//! improve"), with a scripted stand-in for the model. These tests prove the machinery: which practice cases it may learn from,
//! the noise-aware comparison, promotion through the versioned store, and the weekly trigger. Whether a real model writes better
//! fixer instructions is `tests/improve_fixer_real.rs`.

use ergon_rs::self_improve::{self, ReplayCase, ReplayCheck, DEFAULT_IMPROVER_ID, DEFAULT_IMPROVER_INSTRUCTIONS};
use ergon_rs::Config;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const BETTER: &str = "Make the script print the answer 42.";

/// A model that answers by what it is asked. `fix(instructions, case number)` is the script it writes for a practice case;
/// when asked to improve the fixer itself it answers with `meta`. Everything it was shown for the fixer's own improvement is kept.
fn model(meta: &'static str, fix: fn(&str, usize) -> String) -> (String, Arc<Mutex<Vec<Value>>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let kept = kept.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(st.try_clone().unwrap());
                let mut len = 0usize;
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
                }
                let mut body = vec![0u8; len];
                let _ = std::io::Read::read_exact(&mut r, &mut body);
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let (system, user) = (req["messages"][0]["content"].as_str().unwrap_or("").to_string(), req["messages"][1]["content"].as_str().unwrap_or("").to_string());
                let asked: Value = serde_json::from_str(&user).unwrap_or(Value::Null);
                let content = if asked["artifact_id"] == DEFAULT_IMPROVER_ID {
                    kept.lock().unwrap().push(asked.clone());
                    json!({"candidate_content": meta, "note": "better instructions"})
                } else {
                    let n: usize = asked["prompt_or_input"].as_str().unwrap_or("").rsplit("CASE-").next().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
                    json!({"candidate_content": fix(&system, n), "output": "fixed"})
                }
                .to_string();
                let out = json!({"choices": [{"message": {"role": "assistant", "content": content}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
                let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
            });
        }
    });
    (format!("http://{addr}/v1"), seen)
}

fn world(tag: &str, url: &str) -> Config {
    let root = std::env::temp_dir().join(format!("ergon-fixer-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: url.into(), model_id: "stand-in".into(), api_key: Some("k".into()) };
    cfg.ensure_dirs().unwrap();
    cfg
}

/// Twelve practice cases, "CASE-0" to "CASE-11": a broken script, a sample, and what a fixed run must print.
fn practice(c: &Config, n: usize) {
    for i in 0..n {
        self_improve::add_replay_case(&c.data_dir, ReplayCase {
            case_id: format!("improver-tool-{i}"),
            artifact_id: DEFAULT_IMPROVER_ID.into(),
            artifact_kind: "improver".into(),
            setup_files: BTreeMap::from([("sample.txt".to_string(), "41".to_string())]),
            args: vec!["sample.txt".into()],
            prompt_or_input: format!("Fix this tool so it runs on the sample without an error.\n\npub fn main(path) {{ nope() }} CASE-{i}"),
            checks: vec![ReplayCheck::ExpectOk, ReplayCheck::OutputContains("42".into())],
        }).unwrap();
    }
}

/// Fixed by the instructions that ask for 42, broken by any others.
fn by_instructions(system: &str, _case: usize) -> String {
    if system.contains("answer 42") { r#"pub fn main(path) { "42" }"#.into() } else { r#"pub fn main(path) { "41" }"#.into() }
}

/// Fixed only for the first third of the cases whatever the instructions say.
fn by_luck(system: &str, case: usize) -> String {
    if system.contains("answer 42") && case % 6 < 2 { r#"pub fn main(path) { "42" }"#.into() } else { r#"pub fn main(path) { "41" }"#.into() }
}

fn active_instructions(c: &Config) -> String {
    self_improve::artifact_history(&c.data_dir, DEFAULT_IMPROVER_ID)["versions"].as_array().unwrap().iter()
        .find(|v| v["status"] == "active").map(|v| v["content"].as_str().unwrap().to_string()).unwrap()
}

#[test]
fn better_fixer_instructions_are_written_from_some_cases_and_adopted_when_the_rest_show_a_clear_gain() {
    let (url, seen) = model(BETTER, by_instructions);
    let c = world("adopt", &url);
    practice(&c, 12);
    let out = self_improve::propose_improvement_with_model(&c, &c.data_dir, None, DEFAULT_IMPROVER_ID).unwrap();
    assert!(out.promoted, "{out:?}");
    assert_eq!(active_instructions(&c), BETTER);
    // The writer of the better instructions saw practice cases, never the ones the new instructions are judged on.
    let shown: Vec<String> = seen.lock().unwrap()[0]["replay_cases"].as_array().unwrap().iter().map(|x| x["case_id"].as_str().unwrap().to_string()).collect();
    assert!(!shown.is_empty() && shown.len() < 12, "{shown:?}");
    assert_eq!(out.cases_run + shown.len(), 12);
    // ...and what the instructions in use wrote on each of them, and how it went.
    let tried = seen.lock().unwrap()[0]["what_the_current_instructions_wrote_on_practice_cases"].as_array().unwrap().clone();
    assert_eq!(tried.len(), shown.len());
    assert!(tried.iter().all(|t| t["every_check_passed"] == false && t["wrote"].as_str().unwrap().contains("41")), "{tried:?}");
}

#[test]
fn a_gain_on_a_few_cases_is_inside_the_noise_and_nothing_changes() {
    let (url, _) = model(BETTER, by_luck);
    let c = world("noise", &url);
    practice(&c, 12);
    let out = self_improve::propose_improvement_with_model(&c, &c.data_dir, None, DEFAULT_IMPROVER_ID).unwrap();
    assert!(!out.promoted, "{out:?}");
    assert_eq!(active_instructions(&c), DEFAULT_IMPROVER_INSTRUCTIONS);
}

#[test]
fn worse_instructions_or_too_few_practice_cases_change_nothing_and_the_next_try_is_told_what_failed() {
    let (url, seen) = model("Always print 41.", by_instructions);
    let c = world("worse", &url);
    practice(&c, 12);
    assert!(!self_improve::propose_improvement_with_model(&c, &c.data_dir, None, DEFAULT_IMPROVER_ID).unwrap().promoted);
    assert_eq!(active_instructions(&c), DEFAULT_IMPROVER_INSTRUCTIONS);
    assert!(!self_improve::propose_improvement_with_model(&c, &c.data_dir, None, DEFAULT_IMPROVER_ID).unwrap().promoted);
    let asked = seen.lock().unwrap();
    assert!(asked[0]["earlier_attempts_that_did_not_help"].is_null(), "{}", asked[0]);
    assert_eq!(asked[1]["earlier_attempts_that_did_not_help"][0], "Always print 41.");
    // Three practice cases are too few to tell a better fixer from a lucky one.
    let (url, _) = model(BETTER, by_instructions);
    let few = world("few", &url);
    practice(&few, 3);
    assert!(self_improve::propose_improvement_with_model(&few, &few.data_dir, None, DEFAULT_IMPROVER_ID).unwrap_err().contains("no practice cases"));
}

#[test]
fn a_failing_tool_becomes_a_practice_case_for_the_fixer() {
    let c = world("source", "http://127.0.0.1:9/v1");
    let mut lib = ergon_rs::library::Library::load(&c.data_dir);
    let id = lib.publish_tool("Greeter", "Reads a file", vec!["path".into()], r#"pub fn main(path) { host_workspace_read(path)"#.into(), vec![], Value::Null, "ann").unwrap().id;
    let item = lib.get(&id).unwrap();
    self_improve::add_failure_case(&c.data_dir, &item, BTreeMap::from([("x.txt".to_string(), "a".to_string())]), vec!["x.txt".into()]);
    let cases = self_improve::artifact_history(&c.data_dir, DEFAULT_IMPROVER_ID)["replay_cases"].as_array().unwrap().clone();
    assert_eq!(cases.len(), 1);
    assert!(cases[0]["prompt_or_input"].as_str().unwrap().contains("host_workspace_read") && cases[0]["setup_files"]["x.txt"] == "a", "{}", cases[0]);
}
