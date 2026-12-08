//! Each person's live runs live in their own file, so one person's steps never rewrite or wait on another's.
//! Also covers the one-time split of the old single `live_runs.json` and boot recovery across files.

use ergon_rs::live_runs::{self, PersistedLiveRun};
use std::path::PathBuf;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ergon-live-runs-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(id: &str, person: &str, status: &str) -> PersistedLiveRun {
    PersistedLiveRun {
        run_id: id.into(), thread_id: format!("t-{id}"), person_id: person.into(), task: format!("task {id}"),
        started_ms: 1, updated_ms: 1, finished_ms: None, steps: vec![], written_files: vec![],
        status: status.into(), error: None, summary: None, resume_count: 0, snapshot: None,
    }
}

#[test]
fn a_step_for_one_person_leaves_everyone_elses_file_alone() {
    let root = dir("isolated");
    live_runs::record_started(&root, run("r1", "ann", "running")).unwrap();
    live_runs::record_started(&root, run("r2", "bob", "running")).unwrap();
    let bob_file = live_runs::person_runs_path(&root, "bob");
    let before = std::fs::read(&bob_file).unwrap();

    for i in 0..20 {
        live_runs::record_step(&root, "ann", "r1", &format!("step {i}"), &[], None).unwrap();
    }
    live_runs::record_terminal(&root, "ann", "r1", "completed", &[], Some("done".into()), None).unwrap();

    assert_eq!(std::fs::read(&bob_file).unwrap(), before, "bob's file was rewritten by ann's steps");
    assert_ne!(live_runs::person_runs_path(&root, "ann"), bob_file);
    assert_eq!(live_runs::list_for_person(&root, "ann")[0].status, "completed");
    assert_eq!(live_runs::list_for_person(&root, "ann")[0].steps.len(), 20);
    assert_eq!(live_runs::list_for_person(&root, "bob")[0].run_id, "r2");
    assert_eq!(live_runs::get_run(&root, "r2").unwrap().person_id, "bob");
    assert_eq!(live_runs::load_all(&root).len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn many_people_stepping_at_once_lose_nothing() {
    let root = dir("parallel");
    let people: Vec<String> = (0..16).map(|i| format!("p{i}")).collect();
    for p in &people {
        live_runs::record_started(&root, run(&format!("run-{p}"), p, "running")).unwrap();
    }
    std::thread::scope(|s| {
        for p in &people {
            let root = &root;
            s.spawn(move || {
                for i in 0..25 {
                    live_runs::record_step(root, p, &format!("run-{p}"), &format!("s{i}"), &[], None).unwrap();
                }
            });
        }
    });
    for p in &people {
        assert_eq!(live_runs::list_for_person(&root, p)[0].steps.len(), 25, "{p} lost steps");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn boot_splits_the_old_single_file_then_recovers_running_runs() {
    let root = dir("migrate");
    let old = serde_json::json!({"version": 1, "runs": [
        run("a", "ann", "running").to_storage_json(),
        run("b", "bob", "completed").to_storage_json(),
        run("c", "ann", "interrupted").to_storage_json(),
    ]});
    std::fs::write(live_runs::live_runs_path(&root), old.to_string()).unwrap();

    let (recovered, bad) = live_runs::recover_stale_runs_on_boot(&root, true);
    assert_eq!(bad, None);
    assert_eq!(recovered.len(), 1, "only the run that was running is newly interrupted");
    assert_eq!(recovered[0].run_id, "a");
    assert!(!live_runs::live_runs_path(&root).exists(), "the old file is gone once split");
    assert_eq!(live_runs::list_for_person(&root, "ann").len(), 2);
    assert_eq!(live_runs::list_for_person(&root, "bob").len(), 1);
    assert_eq!(live_runs::get_run(&root, "a").unwrap().status, "interrupted");

    // A second boot has nothing left to recover or split.
    let (again, bad) = live_runs::recover_stale_runs_on_boot(&root, true);
    assert!(again.is_empty() && bad.is_none());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_damaged_person_file_is_set_aside_and_reported_without_touching_others() {
    let root = dir("corrupt");
    live_runs::record_started(&root, run("r1", "ann", "completed")).unwrap();
    live_runs::record_started(&root, run("r2", "bob", "completed")).unwrap();
    std::fs::write(live_runs::person_runs_path(&root, "ann"), b"{not json").unwrap();

    let (_, bad) = live_runs::recover_stale_runs_on_boot(&root, true);
    assert_eq!(bad.as_deref(), Some("ann.json"));
    assert!(live_runs::list_for_person(&root, "ann").is_empty());
    assert_eq!(live_runs::list_for_person(&root, "bob").len(), 1);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn odd_or_empty_person_ids_stay_inside_the_runs_folder() {
    let root = dir("names");
    for id in ["", "../../etc/passwd", "a/b", "ann smith"] {
        let p = live_runs::person_runs_path(&root, id);
        assert_eq!(p.parent().unwrap(), root.join("live_runs"), "{id:?} escaped: {p:?}");
    }
    assert_eq!(live_runs::person_runs_path(&root, ""), live_runs::person_runs_path(&root, "default"));
    let _ = std::fs::remove_dir_all(&root);
}
