//! Time saved, measured (docs/SELF-IMPROVEMENT.md, "Time saved").
//!
//! When Ergon learns a task it asks once how long the task takes by hand. Every later finished run of that tool is
//! clocked, and so is the time people spend on the approval cards it raises. A run saved: what the task takes by hand,
//! less what it really took with Ergon (the run plus the card time that came after it). A run whose card the person
//! turned down counts as nothing saved. No dollar figure is made up here. State: `<company>/improve/measured.json` (0600).

use super::{locked, read, s, write};
use crate::records::now_millis;
use crate::Config;
use serde_json::{json, Value};

/// A card left open for hours is not hours of work: each counts for at most this long.
const CARD_CAP_SECS: f64 = 120.0;
/// A card belongs to the run that began before it in the same chat, up to this long after the run ended.
const CARD_WINDOW_MS: u64 = 30 * 60_000;
const KEEP_RUNS: usize = 2000;
const KEEP_CARDS: usize = 4000;

fn load(root: &Config) -> Value {
    read(root, "measured.json", json!({"by_hand": {}, "mine": {}, "asked": [], "runs": [], "cards": []}))
}

/// A number of minutes the way a model hands it over (a number or a string), if it is a sensible one.
pub fn minutes_arg(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|m| m.trim().parse().ok())).filter(|m| (1.0..=1440.0).contains(m))
}

/// What the person said the task takes by hand, in minutes; asked once when the task is learned. It counts for everyone who runs the task.
pub fn set_by_hand(root: &Config, tool: &str, minutes: f64, person: &str) {
    if !(1.0..=1440.0).contains(&minutes) {
        return;
    }
    locked(root, || {
        let mut m = load(root);
        m["by_hand"][tool] = json!({"minutes": minutes, "by": person, "ts": now_millis()});
        write(root, "measured.json", &m);
    });
}

/// A task taught before its by-hand time was asked: what this one person says it takes them, asked on their next run. It also ends that question.
pub fn set_mine(root: &Config, tool: &str, minutes: f64, person: &str) {
    if !(1.0..=1440.0).contains(&minutes) {
        return;
    }
    locked(root, || {
        let mut m = load(root);
        m["mine"][tool][person] = json!({"minutes": minutes, "ts": now_millis()});
        for a in m["asked"].as_array_mut().into_iter().flatten().filter(|a| s(a, "tool") == tool && s(a, "person") == person) {
            a["open"] = json!(false);
        }
        write(root, "measured.json", &m);
    });
}

/// What a run of `tool` by `person` is measured against: their own answer, else what was said when the task was taught.
fn by_hand_of(m: &Value, tool: &str, person: &str) -> Option<f64> {
    m["mine"][tool][person]["minutes"].as_f64().or_else(|| m["by_hand"][tool]["minutes"].as_f64())
}

/// The first time a person runs a task with no by-hand time for them: the line that has the agent ask once, at the end of its reply.
/// Kept, so a person is asked about a task once and never again, whatever they answer.
pub fn ask_once(root: &Config, tool: &str, person: &str, thread: &str) -> Option<String> {
    if thread.is_empty() || by_hand_of(&load(root), tool, person).is_some() {
        return None;
    }
    locked(root, || {
        let mut m = load(root);
        if by_hand_of(&m, tool, person).is_some() || m["asked"].as_array().is_some_and(|a| a.iter().any(|a| s(a, "tool") == tool && s(a, "person") == person)) {
            return None;
        }
        let mut asked = m["asked"].as_array().cloned().unwrap_or_default();
        asked.push(json!({"tool": tool, "person": person, "thread": thread, "ts": now_millis(), "open": true}));
        let skip = asked.len().saturating_sub(KEEP_RUNS);
        m["asked"] = json!(asked[skip..]);
        write(root, "measured.json", &m);
        Some("Ergon shows the time its tools save, and nobody has said how long this job takes this person by hand. End your reply with one short question: roughly how many minutes does this take them by hand today? Ask it once; do not ask again.".to_string())
    })
}

/// The turn after the question: tells the agent what it asked and how to keep the answer. Empty when nothing is waiting.
pub fn answer_note(root: &Config, person: &str, thread: &str) -> String {
    let m = load(root);
    let open = m["asked"].as_array().into_iter().flatten().filter(|a| a["open"] == true && s(a, "person") == person && s(a, "thread") == thread);
    open.map(|a| format!(" You asked this person how long the tool '{0}' takes by hand. If their message answers it, call by_hand_time {{\"tool\": \"{0}\", \"minutes\": <minutes>}} first (half an hour is 30), then carry on with what else they said. If it does not, drop it and do not ask again.", s(a, "tool"))).collect()
}

/// A run has ended: a question asked before it began has had its one turn, so it stops being shown.
pub fn close_asks(root: &Config, person: &str, thread: &str, run_began: u64) {
    let stale = |a: &Value| a["open"] == true && s(a, "person") == person && s(a, "thread") == thread && a["ts"].as_u64().unwrap_or(0) < run_began;
    if !load(root)["asked"].as_array().is_some_and(|a| a.iter().any(stale)) {
        return;
    }
    locked(root, || {
        let mut m = load(root);
        for a in m["asked"].as_array_mut().into_iter().flatten().filter(|a| stale(a)) {
            a["open"] = json!(false);
        }
        write(root, "measured.json", &m);
    });
}

/// A finished run of a tool whose by-hand time is known (nothing is kept for any other tool). `secs` is how long it took, not counting a wait for a yes.
pub fn ran(root: &Config, tool: &str, person: &str, thread: &str, secs: f64) {
    locked(root, || {
        let mut m = load(root);
        let Some(by_hand) = by_hand_of(&m, tool, person) else { return };
        let now = now_millis();
        let run = json!({"tool": tool, "person": person, "thread": thread, "start": now.saturating_sub((secs * 1000.0) as u64), "end": now, "secs": secs, "by_hand": by_hand});
        let mut runs = m["runs"].as_array().cloned().unwrap_or_default();
        runs.push(run);
        let skip = runs.len().saturating_sub(KEEP_RUNS);
        m["runs"] = json!(runs[skip..]);
        write(root, "measured.json", &m);
    });
}

/// A person settled a card; kept (only while some task has a by-hand time) and joined to its run when the page is built.
pub fn card_settled(root: &Config, card: &Value, approved: bool) {
    let (thread, raised) = (s(card, "thread_id"), card["ts"].as_u64().unwrap_or(0));
    if thread.is_empty() || raised == 0 {
        return;
    }
    locked(root, || {
        let mut m = load(root);
        if tasks(&m) == 0 {
            return;
        }
        let mut cards = m["cards"].as_array().cloned().unwrap_or_default();
        cards.push(json!({"thread": thread, "raised": raised, "answered": now_millis(), "approved": approved}));
        let skip = cards.len().saturating_sub(KEEP_CARDS);
        m["cards"] = json!(cards[skip..]);
        write(root, "measured.json", &m);
    });
}

/// Each run with the cards that belong to it: same chat, raised after it began and no later than half an hour after it ended.
/// A card counts from when the run ended (or when it was raised, if later) to when it was answered.
fn joined(m: &Value) -> Vec<Value> {
    let mut runs: Vec<Value> = m["runs"].as_array().cloned().unwrap_or_default();
    for c in m["cards"].as_array().into_iter().flatten() {
        let raised = c["raised"].as_u64().unwrap_or(0);
        let Some(r) = runs.iter_mut().rev().find(|r| s(r, "thread") == s(c, "thread") && r["start"].as_u64().unwrap_or(0) <= raised && raised <= r["end"].as_u64().unwrap_or(0) + CARD_WINDOW_MS) else { continue };
        let from = raised.max(r["end"].as_u64().unwrap_or(0));
        r["cards"] = json!(r["cards"].as_u64().unwrap_or(0) + 1);
        r["card_secs"] = json!(r["card_secs"].as_f64().unwrap_or(0.0) + (c["answered"].as_u64().unwrap_or(0).saturating_sub(from) as f64 / 1000.0).min(CARD_CAP_SECS));
        r["denied"] = json!(r["denied"] == true || c["approved"] != true);
    }
    runs
}

/// How many tasks have a by-hand time: said when the task was taught, or by at least one person since.
fn tasks(m: &Value) -> usize {
    let mut ids: Vec<&String> = ["by_hand", "mine"].iter().filter_map(|k| m[*k].as_object()).flat_map(|o| o.keys()).collect();
    ids.sort();
    ids.dedup();
    ids.len()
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
    let all = joined(&m);
    let runs: Vec<&Value> = all.iter().filter(|r| r["end"].as_u64().unwrap_or(0) >= from).collect();
    let mut people: Vec<(String, usize, f64)> = Vec::new();
    for r in &runs {
        match people.iter_mut().find(|p| p.0 == s(r, "person")) {
            Some(p) => (p.1, p.2) = (p.1 + 1, p.2 + saved(r)),
            None => people.push((s(r, "person").to_string(), 1, saved(r))),
        }
    }
    people.sort_by(|a, b| b.2.total_cmp(&a.2));
    json!({
        "tasks": tasks(&m), "runs": runs.len(), "approvals": runs.iter().map(|r| r["cards"].as_u64().unwrap_or(0)).sum::<u64>(), "turned_down": runs.iter().filter(|r| r["denied"] == true).count(),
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
    fn only_tasks_with_a_by_hand_time_are_measured() {
        let dir = std::env::temp_dir().join(format!("ergon-measured-a-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = super::super::cfg_in(&dir);
        ran(&c, "x", "p1", "t1", 10.0);
        card_settled(&c, &json!({"thread_id": "t1", "ts": now_millis() - 5_000}), true);
        assert_eq!((week(&c, 0)["runs"].as_u64(), week(&c, 0)["tasks"].as_u64()), (Some(0), Some(0)), "no by-hand time, nothing kept");
        assert!(load(&c)["cards"].as_array().unwrap().is_empty(), "no card is kept while no task is measured");
        set_by_hand(&c, "x", 0.5, "p1");
        set_by_hand(&c, "x", 5000.0, "p1");
        ran(&c, "x", "p1", "t1", 10.0);
        assert_eq!(week(&c, 0)["runs"], 0, "a time outside 1 minute to 24 hours is not kept");
        set_by_hand(&c, "x", 30.0, "p1");
        ran(&c, "x", "p1", "t1", 120.0);
        let w = week(&c, 0);
        assert_eq!((w["tasks"].as_u64(), w["runs"].as_u64(), w["by_hand_alone"].as_f64()), (Some(1), Some(1), Some(30.0)), "{w}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_task_taught_before_is_asked_once_per_person_and_counted_from_their_answer() {
        let dir = std::env::temp_dir().join(format!("ergon-measured-d-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = super::super::cfg_in(&dir);
        assert!(ask_once(&c, "old", "p1", "").is_none(), "no chat, no question");
        assert!(ask_once(&c, "old", "p1", "t1").is_some(), "first run by p1: ask");
        assert!(ask_once(&c, "old", "p1", "t1").is_none() && ask_once(&c, "old", "p1", "t2").is_none(), "asked once, whatever they answer");
        assert!(ask_once(&c, "old", "p2", "t3").is_some(), "each person is asked once");
        assert!(answer_note(&c, "p1", "t1").contains("by_hand_time") && answer_note(&c, "p1", "t2").is_empty() && answer_note(&c, "p3", "t1").is_empty(), "the note shows in the chat that was asked, for the person asked");
        close_asks(&c, "p1", "t1", now_millis() - 60_000);
        assert!(!answer_note(&c, "p1", "t1").is_empty(), "a run that began before the question does not close it");
        close_asks(&c, "p1", "t1", now_millis() + 1);
        assert!(answer_note(&c, "p1", "t1").is_empty() && !answer_note(&c, "p2", "t3").is_empty(), "the next run ends p1's question only");
        ran(&c, "old", "p1", "t1", 60.0);
        assert_eq!(week(&c, 0)["runs"], 0, "no figure yet, nothing kept");
        set_mine(&c, "old", 20.0, "p2");
        assert!(answer_note(&c, "p2", "t3").is_empty() && ask_once(&c, "old", "p2", "t3").is_none(), "answered");
        ran(&c, "old", "p2", "t3", 60.0);
        ran(&c, "old", "p1", "t1", 60.0);
        let w = week(&c, 0);
        assert_eq!((w["tasks"].as_u64(), w["runs"].as_u64(), w["by_hand_alone"].as_f64()), (Some(1), Some(1), Some(20.0)), "only p2's run has a figure: {w}");
        set_by_hand(&c, "taught", 30.0, "p1");
        assert!(ask_once(&c, "taught", "p3", "t9").is_none(), "a task taught with a time is not asked about");
        assert_eq!(minutes_arg(&json!("45")), Some(45.0));
        assert_eq!((minutes_arg(&json!(0)), minutes_arg(&json!("soon"))), (None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_card_counts_from_the_end_of_its_run_to_its_answer_and_only_in_its_own_chat() {
        let dir = std::env::temp_dir().join(format!("ergon-measured-b-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let c = super::super::cfg_in(&dir);
        // One run of 120 s (1_000_000 to 1_120_000 ms) of a task that takes 30 minutes by hand.
        let card = |thread: &str, raised: u64, answered: u64, approved: bool| json!({"thread": thread, "raised": raised, "answered": answered, "approved": approved});
        write(&c, "measured.json", &json!({
            "by_hand": {"x": {"minutes": 30.0}},
            "runs": [{"tool": "x", "person": "p1", "thread": "t1", "start": 1_000_000, "end": 1_120_000, "secs": 120.0, "by_hand": 30.0}],
            "cards": [
                card("t1", 1_100_000, 1_150_000, true),   // raised in the run, answered 30 s after it ended: 30 s
                card("other", 1_100_000, 1_150_000, true), // another chat: not this run's
                card("t1", 900_000, 1_150_000, true),      // raised before the run began: not this run's
                card("t1", 1_110_000, 1_115_000, true),    // answered while the run was still going: the run already counts that time
                card("t1", 1_130_000, 1_130_000 + 5 * 3_600_000, true), // left five hours: counts the 2-minute cap
            ],
        }));
        let w = week(&c, 0);
        assert_eq!((w["runs"].as_u64(), w["approvals"].as_u64(), w["turned_down"].as_u64()), (Some(1), Some(3), Some(0)), "{w}");
        assert!((w["with_ergon_secs"].as_f64().unwrap() - (120.0 + 30.0 + 0.0 + 120.0)).abs() < 1e-6, "{w}");
        assert!((w["minutes_saved"].as_f64().unwrap() - (30.0 - 270.0 / 60.0)).abs() < 1e-6, "{w}");
        // A no on any of its cards: the run saved nothing, and the line says so in plain words.
        let mut m = load(&c);
        m["cards"].as_array_mut().unwrap().push(card("t1", 1_125_000, 1_130_000, false));
        write(&c, "measured.json", &m);
        let w = week(&c, 0);
        assert_eq!((w["minutes_saved"].as_f64(), w["turned_down"].as_u64()), (Some(0.0), Some(1)), "{w}");
        assert!(line(&c, &w).unwrap().starts_with("Time saved, measured: 0 minutes over 1 run (p1 0), 4 approvals needed."), "{:?}", line(&c, &w));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
