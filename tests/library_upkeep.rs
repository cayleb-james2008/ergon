//! The shared library looking after itself: undo, rest, share, offer, and learn from a failure.

use ergon_rs::library::{load_suite, Library, Suite};
use ergon_rs::self_improve::{self, OutcomeRecord};
use ergon_rs::{records, upkeep, Config, Person};
use serde_json::{json, Value};
use std::path::PathBuf;

const DAY: u64 = 86_400_000;
const COUNT: &str = r#"pub fn main(path) { let t = host_workspace_read(path); if t.starts_with("error:") { return t; } "ok" }"#;

struct Box_ {
    root: PathBuf,
    lib: Library,
    people: Vec<(Person, PathBuf)>,
}

impl Drop for Box_ {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn company(label: &str, roles: &[(&str, &str)]) -> Box_ {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("upkeep-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let people = roles.iter().map(|(id, role)| (Person { id: id.to_string(), name: id.to_string(), role: role.to_string() }, root.join("people").join(id))).collect();
    Box_ { lib: Library::load(&root), root, people }
}

impl Box_ {
    fn tool(&mut self, name: &str, source: &str, tests: Vec<Value>) -> String {
        self.lib.publish_tool(name, "Counts the rows of a table", vec!["path".into()], source.into(), tests, Value::Null, "ann").unwrap().id
    }
    fn used(&mut self, id: &str, person: &str, good: bool) {
        let version = self.lib.get(id).unwrap().version;
        let rec = OutcomeRecord::from_json(&json!({"artifact_id": id, "artifact_kind": "tool", "artifact_version": version, "person_id": person, "approved": good})).unwrap();
        self_improve::record_outcome(&self.root, Some(&mut self.lib), rec);
    }
    fn tidy(&mut self, now: u64) -> Vec<String> {
        let changes = upkeep::run(&self.root, &self.people, &mut self.lib, now, 60);
        changes.iter().map(|c| format!("{} {}", c["what"].as_str().unwrap(), c["id"].as_str().unwrap())).collect()
    }
}

fn now() -> u64 {
    records::now_millis()
}

#[test]
fn weak_and_unused_items_rest_and_an_administrator_can_bring_them_back() {
    let mut c = company("rest", &[("ann", "estimator")]);
    let weak = c.tool("Flaky", COUNT, vec![]);
    let idle = c.tool("Dusty", COUNT, vec![]);
    for _ in 0..5 {
        c.used(&weak, "ann", false);
    }
    assert_eq!(c.tidy(now()), [format!("library_rested {weak}")]);
    let mut suite = Suite::default();
    suite.install(&weak);
    assert!(!suite.resolved(&c.lib).iter().any(|i| i.id == weak) && c.lib.search("flaky").is_empty());
    assert!(c.lib.get(&weak).unwrap().retired, "still there, only resting");

    assert_eq!(c.tidy(now() + 61 * DAY), [format!("library_rested {idle}")], "shipped items are never rested");

    upkeep::restore(&c.root, &mut c.lib, &weak).unwrap();
    assert!(suite.resolved(&c.lib).iter().any(|i| i.id == weak));
    assert!(c.tidy(now() + 200 * DAY).is_empty(), "a restored item stays");
    assert!(upkeep::restore(&c.root, &mut c.lib, &weak).is_err());
    assert!(Library::load(&c.root).get(&idle).unwrap().retired, "survives a restart");
}

#[test]
fn what_several_people_prove_reaches_everyone_and_is_taken_back_if_it_stops_working() {
    let mut c = company("share", &[("ann", "estimator"), ("bo", "estimator"), ("cy", "estimator"), ("di", "Estimator"), ("ed", "driver")]);
    let id = c.tool("Totals", COUNT, vec![]);
    for _ in 0..3 {
        c.used(&id, "ann", true);
    }
    assert!(c.tidy(now()).is_empty());
    let asked = |c: &Box_, who: usize| records::load_offers(&c.people[who].1).iter().filter(|o| o["item_id"] == id.as_str()).count();
    assert_eq!((asked(&c, 3), asked(&c, 4)), (1, 0), "same role is asked, another role is not");
    c.tidy(now());
    assert_eq!(asked(&c, 3), 1, "asked once");
    assert!(load_suite(&c.people[3].1).installed.is_empty(), "nothing is added without a yes");

    c.used(&id, "bo", true);
    c.used(&id, "cy", true);
    assert_eq!(c.tidy(now()), [format!("library_shared {id}")]);
    assert!(Suite::default().resolved(&c.lib).iter().any(|i| i.id == id));

    for _ in 0..8 {
        c.used(&id, "bo", false);
    }
    assert_eq!(c.tidy(now()), [format!("library_unshared {id}")]);
    assert!(!c.lib.get(&id).unwrap().auto_install);
}

#[test]
fn a_job_two_people_repeat_is_offered_to_each_in_their_own_words() {
    let c = company("repeat", &[("ann", "estimator"), ("bo", "estimator")]);
    for (who, task, times) in [(0, "price list for Acme", 2), (1, "price list for Birch", 1)] {
        let mut cfg = Config { data_dir: c.people[who].1.clone(), workspace_dir: c.root.join("w"), memory_path: c.root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
        cfg.api_key = None;
        cfg.ensure_dirs().unwrap();
        for _ in 0..times {
            records::append_work(&cfg, task, "done", &[], "t", true);
        }
    }
    let mut c = c;
    c.tidy(now());
    for (who, own, other) in [(0, "Acme", "Birch"), (1, "Birch", "Acme")] {
        let offers = records::load_offers(&c.people[who].1);
        assert_eq!(offers.len(), 1);
        let text = offers[0].to_string();
        assert!(text.contains(own) && !text.contains(other), "{text}");
    }
}

#[test]
fn a_failed_run_leaves_an_example_without_the_content_and_counts_against_the_tool() {
    let mut c = company("fail", &[("ann", "estimator")]);
    let id = c.tool("Counter", COUNT, vec![json!({"name": "small", "setup_files": {"t.csv": "a\n1\n"}, "args": ["t.csv"]})]);
    let ws = c.root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("clients.csv"), "client,owed\nAcme Ltd,1200\n").unwrap();
    upkeep::note_failure(&c.root, &ws, &mut c.lib, &id, "ann", "run-1", &json!({"path": "clients.csv"})).unwrap();
    let stored = std::fs::read_to_string(c.root.join("evolution/replay_cases.json")).unwrap();
    assert!(stored.contains("client,owed") && stored.contains("xxxx xxx,9999"), "{stored}");
    assert!(!stored.contains("Acme") && !stored.contains("1200"), "{stored}");
    assert!(stored.contains(&format!("{id}-test-small")), "a fix is judged on the old tests too");
    assert_eq!(self_improve::outcomes(&c.root).iter().filter(|o| o.approved == Some(false)).count(), 1);
}

#[test]
fn a_fix_survives_its_own_successful_uses_and_goes_back_when_people_hit_errors() {
    let mut c = company("live", &[("ann", "estimator")]);
    let sandbox = Config { data_dir: c.root.clone(), workspace_dir: c.root.join("w"), memory_path: c.root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let id = c.tool("Greeter", r#"pub fn main(path) { "hello" }"#, vec![]);
    self_improve::add_replay_case(&c.root, self_improve::ReplayCase::from_json(&json!({"artifact_id": id, "artifact_kind": "tool", "case_id": "c", "args": ["x"], "checks": [{"type": "output_contains", "value": "there"}]})).unwrap()).unwrap();
    assert!(self_improve::evaluate_and_maybe_promote(&c.root, &sandbox, Some(&mut c.lib), &id, "tool", r#"pub fn main(path) { "hello there" }"#, vec!["path".into()], "ann", "friendlier").unwrap().promoted);
    for who in ["ann", "bo"] {
        let rec = OutcomeRecord::from_json(&json!({"artifact_id": id, "artifact_kind": "tool", "artifact_version": 2, "person_id": who})).unwrap();
        assert_eq!(self_improve::record_outcome(&c.root, Some(&mut c.lib), rec).rolled_back_to, None);
    }
    for who in ["ann", "bo"] {
        self_improve::record_failure(&c.root, &mut c.lib, &id, who, "run");
    }
    assert_eq!(c.lib.get(&id).unwrap().version, 1);
}

#[test]
fn a_change_that_does_worse_on_the_stored_examples_is_undone() {
    let mut c = company("undo", &[("ann", "estimator")]);
    let sandbox = Config { data_dir: c.root.clone(), workspace_dir: c.root.join("w"), memory_path: c.root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    let id = c.tool("Greeter", r#"pub fn main(path) { "hello" }"#, vec![json!({"name": "greets", "args": ["x"], "expect_output_contains": "hello"})]);
    let better = r#"pub fn main(path) { "hello there" }"#;
    let case = |id: &str, case_id: &str, want: &str| self_improve::ReplayCase::from_json(&json!({"artifact_id": id, "artifact_kind": "tool", "case_id": case_id, "args": ["x"], "checks": [{"type": "output_contains", "value": want}]})).unwrap();
    self_improve::add_replay_case(&c.root, case(&id, "greets", "hello")).unwrap();
    self_improve::add_replay_case(&c.root, case(&id, "there", "there")).unwrap();
    let ev = self_improve::evaluate_and_maybe_promote(&c.root, &sandbox, Some(&mut c.lib), &id, "tool", better, vec!["path".into()], "ann", "friendlier").unwrap();
    assert!(ev.promoted, "{}", ev.detail);
    assert!(c.tidy(now()).is_empty(), "better on the examples, so it stays");

    // A correction replaces the examples: now the earlier wording is what is wanted.
    self_improve::add_replay_case(&c.root, case(&id, "there", "hello")).unwrap();
    self_improve::add_replay_case(&c.root, self_improve::ReplayCase::from_json(&json!({"artifact_id": id, "artifact_kind": "tool", "case_id": "greets", "args": ["x"], "checks": [{"type": "output_not_contains", "value": "there"}]})).unwrap()).unwrap();
    assert_eq!(c.tidy(now()), [format!("library_undone {id}")]);
    assert!(!c.lib.get(&id).unwrap().source.contains("there"));
}

#[test]
fn a_routine_of_shared_tools_is_shared_only_on_a_yes_and_each_step_stays_its_own_tool() {
    let mut c = company("routine", &[("ann", "estimator")]);
    let (a, b) = (c.tool("Pull quotes", COUNT, vec![]), c.tool("Price quotes", COUNT, vec![]));
    let dir = c.people[0].1.clone();
    std::fs::create_dir_all(&dir).unwrap();
    upkeep::offer_workflow(&dir, "ann", &c.lib, "One tool only", &[format!("run {a}")]);
    assert!(records::load_offers(&dir).is_empty());
    let steps = [format!("run {a} on the inbox"), format!("run {b}"), "write the summary".to_string()];
    upkeep::offer_workflow(&dir, "ann", &c.lib, "Morning quotes", &steps);
    let offer = records::load_offers(&dir).remove(0);
    assert!(c.lib.get("morning-quotes").is_none(), "nothing shared before the yes");
    let item = upkeep::publish_workflow(&mut c.lib, &offer, "ann").unwrap();
    assert_eq!((item.kind.as_str(), item.origin()), ("subagent", "learned"));
    assert_eq!(upkeep::named_tools(&c.lib, &item.instructions), [a, b]);
}

#[test]
fn a_step_run_inside_another_tool_is_scored_on_its_own() {
    let mut c = company("nested", &[("ann", "estimator")]);
    let inner = c.tool("Inner step", COUNT, vec![]);
    c.lib.save(&c.root);
    let cfg = Config { data_dir: c.root.clone(), workspace_dir: c.root.join("w"), memory_path: c.root.join("m.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    std::fs::write(cfg.workspace_dir.join("t.csv"), "a\n").unwrap();
    let outer = format!(r#"pub fn main(path) {{ host_run_tool("{inner}", [path]) }}"#);
    ergon_rs::skills::take_nested();
    ergon_rs::skills::run_library_skill(&cfg, &outer, &["t.csv".into()]).unwrap();
    assert_eq!(ergon_rs::skills::take_nested(), [(inner, vec!["t.csv".to_string()], true)]);
}
