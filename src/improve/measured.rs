//! Time saved, measured (docs/SELF-IMPROVEMENT.md, "Time saved").
//!
//! When Ergon learns a task it asks once how long the task takes by hand. Every later finished run of that tool is
//! clocked, and so is the time people spend on the approval cards it raises. A run saved: what the task takes by hand,
//! less what it really took with Ergon (the run plus its card time). A card the person turned down counts as nothing
//! saved. No dollar figure is made up here. State: `<company>/improve/measured.json` (0600).

use super::{locked, read, s, write};
use crate::records::now_millis;
use crate::Config;
use serde_json::{json, Value};

/// A card left open for hours is not hours of work: each counts for at most this long.
const CARD_CAP_SECS: f64 = 120.0;
/// A card belongs to the run that began before it in the same chat, up to this long after the run ended.
const CARD_WINDOW_MS: u64 = 30 * 60_000;
const KEEP_RUNS: usize = 2000;

fn load(root: &Config) -> Value {
    read(root, "measured.json", json!({"by_hand": {}, "runs": []}))
}

/// What the person said the task takes by hand, in minutes; asked once when the task is learned.
pub fn set_by_hand(root: &Config, tool: &str, minutes: f64, person: &str) {
    if !(1.0..=1440.0).contains(&minutes) {
        return;
    }
    locked(|| {
        let mut m = load(root);
        m["by_hand"][tool] = json!({"minutes": minutes, "by": person, "ts": now_millis()});
        write(root, "measured.json", &m);
    });
}

/// A finished run of a tool whose by-hand time is known (nothing is kept for any other tool). `secs` is how long it took, not counting a wait for a yes.
pub fn ran(root: &Config, tool: &str, person: &str, thread: &str, secs: f64) {
    locked(|| {
        let mut m = load(root);
        let Some(by_hand) = m["by_hand"][tool]["minutes"].as_f64() else { return };
        let now = now_millis();
        let run = json!({"tool": tool, "person": person, "thread": thread, "start": now.saturating_sub((secs * 1000.0) as u64), "end": now, "secs": secs, "by_hand": by_hand, "cards": 0, "card_secs": 0.0, "denied": false});
        let mut runs = m["runs"].as_array().cloned().unwrap_or_default();
        runs.push(run);
        let skip = runs.len().saturating_sub(KEEP_RUNS);
        m["runs"] = json!(runs[skip..]);
        write(root, "measured.json", &m);
    });
}

/// A person settled a card: add what it cost them to the run in that chat it belongs to.
pub fn card_settled(root: &Config, card: &Value, approved: bool) {
    let (thread, raised, now) = (s(card, "thread_id"), card["ts"].as_u64().unwrap_or(0), now_millis());
    if thread.is_empty() || raised == 0 {
        return;
    }
    locked(|| {
        let mut m = load(root);
        let Some(run) = m["runs"].as_array_mut().and_then(|r| r.iter_mut().rev().find(|r| s(r, "thread") == thread && r["start"].as_u64().unwrap_or(0) <= raised && raised <= r["end"].as_u64().unwrap_or(0) + CARD_WINDOW_MS)) else { return };
        run["cards"] = json!(run["cards"].as_u64().unwrap_or(0) + 1);
        run["card_secs"] = json!(run["card_secs"].as_f64().unwrap_or(0.0) + (now.saturating_sub(raised) as f64 / 1000.0).min(CARD_CAP_SECS));
        run["denied"] = json!(run["denied"] == true || !approved);
        write(root, "measured.json", &m);
    });
}

/// Minutes one run saved: by hand, less the run and its card time. Turned down counts as nothing.
fn saved(run: &Value) -> f64 {
    if run["denied"] == true {
        return 0.0;
    }
    run["by_hand"].as_f64().unwrap_or(0.0) - (run["secs"].as_f64().unwrap_or(0.0) + run["card_secs"].as_f64().unwrap_or(0.0)) / 60.0
}

/// The weekly figures: runs, measured minutes saved, what the by-hand times alone would claim, approvals, and each person's share.
pub fn week(root: &Config, from: u64) -> Value {
    let m = load(root);
    let runs: Vec<&Value> = m["runs"].as_array().into_iter().flatten().filter(|r| r["end"].as_u64().unwrap_or(0) >= from).collect();
    let mut people: Vec<(String, usize, f64)> = Vec::new();
    for r in &runs {
        match people.iter_mut().find(|p| p.0 == s(r, "person")) {
            Some(p) => (p.1, p.2) = (p.1 + 1, p.2 + saved(r)),
            None => people.push((s(r, "person").to_string(), 1, saved(r))),
        }
    }
    people.sort_by(|a, b| b.2.total_cmp(&a.2));
    json!({
        "tasks": m["by_hand"].as_object().map_or(0, |o| o.len()), "runs": runs.len(), "approvals": runs.iter().map(|r| r["cards"].as_u64().unwrap_or(0)).sum::<u64>(), "turned_down": runs.iter().filter(|r| r["denied"] == true).count(),
        "minutes_saved": runs.iter().fold(0.0, |a, r| a + saved(r)), "by_hand_alone": runs.iter().fold(0.0, |a, r| a + r["by_hand"].as_f64().unwrap_or(0.0)),
        "with_ergon_secs": runs.iter().fold(0.0, |a, r| a + r["secs"].as_f64().unwrap_or(0.0) + r["card_secs"].as_f64().unwrap_or(0.0)),
        "people": people.iter().map(|p| json!({"person_id": p.0, "runs": p.1, "minutes_saved": p.2})).collect::<Vec<_>>(),
    })
}

/// The people's names, read straight from the list (loading it would move a damaged file aside).
fn names(root: &Config) -> Vec<(String, String)> {
    let v: Value = std::fs::read_to_string(root.data_dir.join("people.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null);
    let listed = v["people"].as_array().into_iter().flatten().map(|p| (s(p, "id").to_string(), s(p, "name").to_string()));
    std::iter::once(("default".to_string(), "You".to_string())).chain(listed).collect()
}

/// One plain line for the weekly page, or nothing when no measured task ran this week.
pub fn line(root: &Config, w: &Value) -> Option<String> {
    let runs = w["runs"].as_u64().filter(|n| *n > 0)?;
    let approvals = w["approvals"].as_u64().unwrap_or(0);
    let names = names(root);
    let who: Vec<String> = w["people"].as_array().into_iter().flatten().take(3).map(|p| {
        let id = s(p, "person_id");
        format!("{} {:.0}", names.iter().rev().find(|n| n.0 == id).map_or(id, |n| n.1.as_str()), p["minutes_saved"].as_f64().unwrap_or(0.0))
    }).collect();
    let plural = |n: u64, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    Some(format!(
        "Time saved, measured: {:.0} minutes over {} ({}), {} needed. Estimated from the by-hand times alone: {:.0}.",
        w["minutes_saved"].as_f64().unwrap_or(0.0), plural(runs, "run"), who.join(", "), plural(approvals, "approval"), w["by_hand_alone"].as_f64().unwrap_or(0.0)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_saves_what_it_takes_by_hand_less_what_it_really_took() {
        let run = json!({"by_hand": 40.0, "secs": 180.0, "card_secs": 60.0, "denied": false});
        assert!((saved(&run) - 36.0).abs() < 1e-9);
        assert_eq!(saved(&json!({"by_hand": 40.0, "secs": 1.0, "card_secs": 1.0, "denied": true})), 0.0);
        assert!(saved(&json!({"by_hand": 5.0, "secs": 600.0, "card_secs": 0.0, "denied": false})) < 0.0, "a slower run shows as lost time, not hidden");
    }

    #[test]
    fn only_tasks_with_a_by_hand_time_are_measured_and_a_card_adds_its_time_to_its_own_chat() {
        let dir = std::env::temp_dir().join(format!("ergon-measured-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = super::super::cfg_in(&dir);
        ran(&c, "x", "p1", "t1", 10.0);
        assert_eq!(week(&c, 0)["runs"], 0, "no by-hand time, nothing kept");
        set_by_hand(&c, "x", 0.5, "p1");
        set_by_hand(&c, "x", 5000.0, "p1");
        ran(&c, "x", "p1", "t1", 10.0);
        assert_eq!(week(&c, 0)["runs"], 0, "a time outside 1 minute to 24 hours is not kept");
        set_by_hand(&c, "x", 30.0, "p1");
        ran(&c, "x", "p1", "t1", 120.0);
        card_settled(&c, &json!({"thread_id": "t1", "ts": now_millis() - 45_000}), true);
        card_settled(&c, &json!({"thread_id": "other", "ts": now_millis() - 45_000}), true);
        card_settled(&c, &json!({"thread_id": "t1", "ts": now_millis() - 3_600_000 * 5}), true);
        let w = week(&c, 0);
        assert_eq!((w["runs"].as_u64(), w["approvals"].as_u64(), w["turned_down"].as_u64()), (Some(1), Some(1), Some(0)), "{w}");
        assert!((w["minutes_saved"].as_f64().unwrap() - 27.25).abs() < 0.05, "30 by hand less 2:00 of run and 0:45 of card: {w}");
        assert_eq!(w["by_hand_alone"], 30.0);
        card_settled(&c, &json!({"thread_id": "t1", "ts": now_millis() - 60_000}), false);
        let w = week(&c, 0);
        assert_eq!((w["minutes_saved"].as_f64(), w["turned_down"].as_u64()), (Some(0.0), Some(1)), "a no counts nothing: {w}");
        assert!(line(&c, &w).unwrap().starts_with("Time saved, measured: 0 minutes over 1 run (p1 0), 2 approvals needed."), "{:?}", line(&c, &w));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
