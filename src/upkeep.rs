//! Looks after the shared library as people work: undoes a change that tests worse than what it
//! replaced, rests items that keep failing or sit unused, offers what works to people in the same
//! role, shares it with everyone once several people have proven it, and notices work a team repeats.
//! Everything here is logged, reversible by an administrator and stopped by the improvement pause
//! switch. See `docs/SELF-IMPROVEMENT.md`.

use crate::library::{Library, LibraryItem};
use crate::{records, self_improve, Person};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const DAY_MS: u64 = 86_400_000;
/// Uses needed before an item's record says anything.
const MIN_USES: usize = 5;
/// Rested when this share of its uses, or fewer, went well.
const WEAK: f64 = 0.34;
/// Offered to peers, and shared with everyone, only at this share or better.
const GOOD: f64 = 0.8;
pub const UNUSED_DAYS: u64 = 60;

fn state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("evolution").join("upkeep.json")
}

pub fn state(data_dir: &Path) -> Value {
    std::fs::read_to_string(state_path(data_dir)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}))
}

fn save_state(data_dir: &Path, v: &Value) {
    let p = state_path(data_dir);
    if let Some(dir) = p.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = crate::tools::atomic_write_bytes_with_mode(&p, v.to_string().as_bytes(), Some(0o600));
}

#[derive(Default)]
struct Record {
    uses: usize,
    good: usize,
    people: BTreeSet<String>,
    good_people: BTreeSet<String>,
    last: u64,
}

impl Record {
    fn share(&self) -> f64 {
        self.good as f64 / self.uses.max(1) as f64
    }
}

/// How each item has done on the version in use now.
fn records_by_item(data_dir: &Path, lib: &Library) -> BTreeMap<String, Record> {
    let mut out: BTreeMap<String, Record> = BTreeMap::new();
    for o in self_improve::outcomes(data_dir) {
        let Some(item) = lib.get(&o.artifact_id) else { continue };
        let r = out.entry(item.id.clone()).or_default();
        r.last = r.last.max(o.ts_ms);
        if o.artifact_version != item.version.max(1) {
            continue;
        }
        r.uses += 1;
        r.people.insert(o.person_id.clone());
        if o.approved != Some(false) && o.quality_score >= 0.5 {
            r.good += 1;
            r.good_people.insert(o.person_id.clone());
        }
    }
    out
}

/// Only what the company's own agents made is looked after: shipped items never change by themselves.
fn learned(i: &LibraryItem) -> bool {
    !i.builtin && i.author != "ergon" && matches!(i.kind.as_str(), "skill" | "tool" | "subagent")
}

/// One pass. `unused_days` is how long an item may sit unused before it is rested.
/// Returns what changed, in the words an administrator reads.
pub fn run(data_dir: &Path, people: &[(Person, PathBuf)], lib: &mut Library, now: u64, unused_days: u64) -> Vec<Value> {
    let empty = std::collections::HashMap::new();
    run_excluding(data_dir, people, lib, now, unused_days, &empty)
}

pub fn run_excluding(
    data_dir: &Path,
    people: &[(Person, PathBuf)],
    lib: &mut Library,
    now: u64,
    unused_days: u64,
    excluded_tasks: &std::collections::HashMap<String, Vec<String>>,
) -> Vec<Value> {
    let mut st = state(data_dir);
    let mut changes: Vec<Value> = Vec::new();
    let mut note = |what: &str, item: &LibraryItem, why: String| {
        self_improve::log_library_event(data_dir, what, &item.id, &item.kind, item.version, &why);
        changes.push(json!({"ts": now, "what": what, "id": item.id, "name": item.name, "why": why}));
    };

    // 1. A change that now does worse on the stored examples than what it replaced goes back.
    for item in lib.items.clone() {
        if learned(&item) && self_improve::undo_if_worse(data_dir, lib, &item.id) {
            note("library_undone", &item, "the earlier version does better on the stored examples".into());
        }
    }

    let recs = records_by_item(data_dir, lib);
    let kept: BTreeSet<String> = st["kept"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect();
    let none = Record::default();
    for item in lib.items.clone() {
        if !learned(&item) || item.retired {
            continue;
        }
        let r = recs.get(&item.id).unwrap_or(&none);
        let first = st["first_seen"][&item.id].as_u64().unwrap_or(now);
        st["first_seen"][&item.id] = json!(first);
        let shared_by_us = st["shared"][&item.id].is_object();
        // 2. Rest what keeps failing or nobody uses. Restoring it means it is never rested again.
        let idle = now.saturating_sub(r.last.max(first)) >= unused_days * DAY_MS;
        let weak = r.uses >= MIN_USES && r.share() <= WEAK;
        if !kept.contains(&item.id) && (weak || idle) {
            let why = if weak { format!("worked {} of {} times", r.good, r.uses) } else { format!("not used for {unused_days} days") };
            if let Some(i) = lib.items.iter_mut().find(|i| i.id == item.id) {
                i.retired = true;
                if shared_by_us {
                    i.auto_install = false;
                }
            }
            st["shared"].as_object_mut().map(|o| o.remove(&item.id));
            note("library_rested", &item, why);
            continue;
        }
        // 3. Proven by several people: everyone gets it. Taken back if it stops working.
        let proven = r.uses >= MIN_USES && r.good_people.len() >= 3 && r.share() >= GOOD;
        if proven && !item.auto_install && !kept.contains(&item.id) {
            if let Some(i) = lib.items.iter_mut().find(|i| i.id == item.id) {
                i.auto_install = true;
            }
            st["shared"][&item.id] = json!({"ts": now});
            note("library_shared", &item, format!("worked {} of {} times for {} people", r.good, r.uses, r.good_people.len()));
        } else if shared_by_us && r.uses >= MIN_USES && r.share() < 0.5 {
            if let Some(i) = lib.items.iter_mut().find(|i| i.id == item.id) {
                i.auto_install = false;
            }
            st["shared"].as_object_mut().map(|o| o.remove(&item.id));
            note("library_unshared", &item, format!("worked only {} of {} times since", r.good, r.uses));
        } else if !item.auto_install && r.good >= 3 && r.share() >= GOOD {
            // 4. Working well for someone: ask people in the same role.
            offer_to_peers(people, &item, r, now);
        }
    }
    offer_team_repeats(people, lib, now, excluded_tasks);
    if !changes.is_empty() {
        lib.save(data_dir);
        let mut log = st["changes"].as_array().cloned().unwrap_or_default();
        log.extend(changes.clone());
        let skip = log.len().saturating_sub(100);
        st["changes"] = json!(log[skip..]);
    }
    save_state(data_dir, &st);
    changes
}

/// The shared scripts a routine's text names, so each step is scored and fixed on its own.
pub fn named_tools(lib: &Library, text: &str) -> Vec<String> {
    let words: BTreeSet<&str> = text.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')).collect();
    lib.items.iter().filter(|i| !i.builtin && !i.retired && matches!(i.kind.as_str(), "skill" | "tool") && words.contains(i.id.as_str())).map(|i| i.id.clone()).collect()
}

/// A routine of two or more shared tools was saved: ask its person whether coworkers may have it.
/// Their words reach the library only on that yes.
pub fn offer_workflow(person_dir: &Path, person_id: &str, lib: &Library, title: &str, steps: &[String]) {
    let text = steps.join("\n");
    if named_tools(lib, &text).len() < 2 || crate::harness_memory::contains_secret_pattern(&format!("{title}\n{text}")) {
        return;
    }
    let person = Person { id: person_id.to_string(), name: String::new(), role: String::new() };
    add_offer(&person, person_dir, json!({
        "kind": "share_workflow",
        "key": format!("workflow:{}", crate::slugify(title)),
        "name": title,
        "steps": steps,
        "title": format!("Would this help your team? Share \"{}\"", crate::truncate(title, 60)),
        "detail": format!("{} steps. Coworkers who do the same job could run it too.", steps.len()),
    }), records::now_millis());
}

/// The yes: the routine becomes one shared helper, scored as a whole.
pub fn publish_workflow(lib: &mut Library, offer: &Value, author: &str) -> Result<LibraryItem, String> {
    let name = offer["name"].as_str().unwrap_or("").trim();
    let steps = crate::tools::string_list(&offer["steps"]);
    let id: String = crate::slugify(name).chars().take(64).collect::<String>().trim_end_matches('-').to_string();
    if name.is_empty() || steps.is_empty() {
        return Err("that routine has no name or no steps".into());
    }
    let list: Vec<String> = steps.iter().enumerate().map(|(i, s)| format!("{}. {s}", i + 1)).collect();
    let instructions = format!("Do this routine in order, checking each result before the next step. If a step fails, say which one.\n{}", list.join("\n"));
    if let Some(i) = lib.items.iter_mut().find(|i| i.id == id) {
        if i.kind != "subagent" || i.author != author {
            return Err(format!("something else in the library is already called \"{name}\""));
        }
        i.instructions = instructions;
        i.version += 1;
        i.retired = false;
        return Ok(i.clone());
    }
    let mut item = crate::library::item(&id, "subagent", name, "A routine a coworker taught Ergon.", author);
    item.instructions = instructions;
    lib.items.push(item.clone());
    Ok(item)
}

/// An administrator brings an item back, or takes it back out of everyone's suite. Either way the
/// library leaves it alone from then on.
pub fn restore(data_dir: &Path, lib: &mut Library, id: &str) -> Result<(), String> {
    let mut st = state(data_dir);
    let shared = st["shared"].as_object_mut().and_then(|o| o.remove(id)).is_some();
    let item = lib.items.iter_mut().find(|i| i.id == id).ok_or("no such library item")?;
    if item.retired {
        item.retired = false;
    } else if shared {
        item.auto_install = false;
    } else {
        return Err("nothing to bring back for that item".into());
    }
    let (kind, version) = (item.kind.clone(), item.version);
    lib.save(data_dir);
    let mut kept = st["kept"].as_array().cloned().unwrap_or_default();
    kept.push(json!(id));
    st["kept"] = json!(kept);
    save_state(data_dir, &st);
    self_improve::log_library_event(data_dir, "library_restored", id, &kind, version, "brought back by an administrator");
    Ok(())
}

pub(crate) fn add_offer(person: &Person, dir: &Path, mut offer: Value, now: u64) {
    records::with_records_lock(dir, || {
    let mut offers = records::load_offers(dir);
    if offers.iter().any(|o| o["key"] == offer["key"]) {
        return; // asked once; a no stays a no
    }
    let id = format!("o{now}-lib{}", offers.len() + 1);
    offer["id"] = json!(id);
    offer["ts"] = json!(now);
    offer["status"] = json!("pending");
    let (title, detail) = (offer["title"].as_str().unwrap_or("").to_string(), offer["detail"].as_str().unwrap_or("").to_string());
    offers.push(offer);
    let body = json!({"offers": offers}).to_string();
    if crate::tools::atomic_write_bytes_with_mode(&records::offers_path(dir), body.as_bytes(), Some(0o600)).is_ok() {
        crate::proactive_offers::emit_notification(dir, None, &person.id, "proactive_offer", &title, &detail, "offer", &id);
    }
    });
}

fn offer_to_peers(people: &[(Person, PathBuf)], item: &LibraryItem, r: &Record, now: u64) {
    let role_of = |p: &Person| p.role.trim().to_lowercase();
    let roles: BTreeSet<String> = people.iter().filter(|(p, _)| r.good_people.contains(&p.id)).map(|(p, _)| role_of(p)).filter(|r| !r.is_empty()).collect();
    for (p, dir) in people {
        if r.people.contains(&p.id) || p.id == item.author || !roles.contains(&role_of(p)) || crate::library::load_suite(dir).installed.contains(&item.id) {
            continue;
        }
        add_offer(p, dir, json!({
            "kind": "install_library_tool",
            "key": format!("libtool:{}", item.id),
            "item_id": item.id,
            "title": format!("Would this help? {}", item.name),
            "detail": format!("It has been working well for others who do your kind of job: {}", item.description),
        }), now);
    }
}

/// The same kind of task finished by two or more people, three or more times in all, where nobody
/// alone has done it enough to be offered it. Each person only ever sees their own wording.
fn offer_team_repeats(
    people: &[(Person, PathBuf)],
    lib: &Library,
    now: u64,
    excluded_tasks: &std::collections::HashMap<String, Vec<String>>,
) {
    let templates: BTreeSet<&str> = lib.items.iter().filter(|i| i.kind == "app").map(|i| i.template.as_str()).collect();
    let mut groups: BTreeMap<String, BTreeMap<usize, (usize, String)>> = BTreeMap::new();
    for (n, (person, dir)) in people.iter().enumerate() {
        let excluded = excluded_tasks.get(&person.id);
        for e in records::load_work(dir).iter().rev().take(500) {
            let task = e["task"].as_str().unwrap_or("");
            let key = records::pattern_key(task);
            if e["finished"] == false
                || e["answered"] == true
                || key.is_empty()
                || templates.contains(task)
                || excluded.is_some_and(|list| list.iter().any(|t| t == task))
            {
                continue;
            }
            groups.entry(key).or_default().entry(n).or_insert((0, task.to_string())).0 += 1;
        }
    }
    for (key, who) in groups {
        let total: usize = who.values().map(|v| v.0).sum();
        if who.len() < 2 || total < 3 {
            continue;
        }
        for (n, (_, task)) in who.iter().filter(|(_, v)| v.0 < 3).map(|(n, v)| (*n, v)) {
            let (p, dir) = &people[n];
            add_offer(p, dir, json!({
                "kind": "repeat_task",
                "key": key,
                "template": task,
                "title": "Would this help? One tap for a job your team repeats",
                "detail": format!("You and others keep asking for this: \"{}\". Make it one tap?", crate::truncate(task, 80)),
            }), now);
        }
    }
}

/// Whether to ask the model if a tool would help this person: at most once a day, and only after
/// three more finished jobs, so a quiet desk costs nothing.
pub fn due_for_a_look(data_dir: &Path, person_id: &str, person_dir: &Path, now: u64) -> bool {
    due_for_a_look_excluding(data_dir, person_id, person_dir, now, &[])
}

pub fn due_for_a_look_excluding(
    data_dir: &Path,
    person_id: &str,
    person_dir: &Path,
    now: u64,
    excluded_tasks: &[String],
) -> bool {
    let done = records::load_work(person_dir)
        .iter()
        .filter(|e| {
            e["finished"] != false
                && !excluded_tasks
                    .iter()
                    .any(|t| t == e["task"].as_str().unwrap_or(""))
        })
        .count() as u64;
    let mut st = state(data_dir);
    let last = &st["looked"][person_id];
    if done < last["jobs"].as_u64().unwrap_or(0) + 3 || now < last["ts"].as_u64().map_or(0, |t| t + DAY_MS) {
        return false;
    }
    st["looked"][person_id] = json!({"jobs": done, "ts": now});
    save_state(data_dir, &st);
    true
}

/// Keeps a sample's shape (headings, separators, blanks, number layout) and none of its content.
fn mask(text: &str) -> String {
    let mut lines = text.lines().take(20);
    let head = lines.next().unwrap_or("").to_string();
    std::iter::once(head)
        .chain(lines.map(|l| l.chars().map(|c| if c.is_numeric() { '9' } else if c.is_alphabetic() { 'x' } else { c }).collect()))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n"
}

/// A library script failed in real use. Counts against it and, when the input was a table, keeps a
/// content-free copy of its shape as an example the next version has to handle.
pub fn note_failure(data_dir: &Path, workspace: &Path, lib: &mut Library, id: &str, person_id: &str, run_id: &str, args: &Value) -> Option<self_improve::OutcomeSummary> {
    let item = lib.get(id).filter(learned)?;
    let mut setup = BTreeMap::new();
    let mut call = Vec::new();
    for name in &item.params {
        let v = args[name].as_str().unwrap_or("");
        let table = [".csv", ".tsv"].into_iter().find(|ext| v.to_lowercase().ends_with(ext));
        let read = table.and_then(|ext| Some((ext, std::fs::read_to_string(crate::sandbox_path_resolving(workspace, v, true).ok()?).ok()?)));
        match read {
            Some((ext, text)) => {
                let file = format!("sample{}{ext}", setup.len() + 1);
                setup.insert(file.clone(), mask(&text));
                call.push(file);
            }
            None => call.push(mask(&format!("\n{v}")).trim().to_string()),
        }
    }
    if !setup.is_empty() {
        self_improve::add_failure_case(data_dir, &item, setup, call);
    }
    self_improve::record_failure(data_dir, lib, id, person_id, run_id)
}

/// Items that failed since the last attempt get one rewrite from the company's model. It only
/// replaces the old one if it passes every example the old one passed and at least one more.
pub fn fix_failing(cfg: &crate::Config, shared: &std::sync::Mutex<Library>) {
    let mut st = state(&cfg.data_dir);
    let mut failures: BTreeMap<String, u64> = BTreeMap::new();
    for o in self_improve::outcomes(&cfg.data_dir) {
        if o.approved == Some(false) {
            *failures.entry(o.artifact_id).or_default() += 1;
        }
    }
    for (id, n) in failures {
        if n < 2 || st["tried"][&id].as_u64().unwrap_or(0) >= n {
            continue;
        }
        // The model call runs on a copy so the library is not locked while it thinks.
        let mut copy = shared.lock().unwrap().clone();
        let Some(before) = copy.get(&id).filter(|i| learned(i) && !i.retired) else { continue };
        st["tried"][&id] = json!(n);
        save_state(&cfg.data_dir, &st);
        if self_improve::propose_improvement_with_model(cfg, &cfg.data_dir, Some(&mut copy), &id).is_ok_and(|e| e.promoted) {
            let mut lib = shared.lock().unwrap();
            if let (Some(new), Some(i)) = (copy.get(&id), lib.items.iter_mut().find(|i| i.id == id && i.version == before.version)) {
                *i = new;
                lib.save(&cfg.data_dir);
            }
        }
    }
}

/// The fixer's own instructions are improved like any other wording: when what it wrote keeps being turned down, it is asked
/// for better instructions, which are judged on practice cases (earlier failures) it was not shown, and only a clear gain
/// replaces them. At most once every three days, and only with enough practice cases.
pub fn improve_the_fixer(cfg: &crate::Config, shared: &std::sync::Mutex<Library>) {
    let (made, kept, _) = self_improve::fixer_record(&cfg.data_dir);
    let mut st = state(&cfg.data_dir);
    let now = crate::records::now_millis();
    if made < 2 || (made - kept) * 3 < made || now.saturating_sub(st["fixer_looked"].as_u64().unwrap_or(0)) < 3 * DAY_MS {
        return;
    }
    st["fixer_looked"] = json!(now);
    save_state(&cfg.data_dir, &st);
    let mut copy = shared.lock().unwrap().clone();
    let _ = self_improve::propose_improvement_with_model(cfg, &cfg.data_dir, Some(&mut copy), self_improve::DEFAULT_IMPROVER_ID);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_sample_keeps_its_shape_and_none_of_its_content() {
        let out = super::mask("client,amount\nAcme Ltd,\"$1,299.00\"\nBo,\n");
        assert_eq!(out, "client,amount\nxxxx xxx,\"$9,999.99\"\nxx,\n");
    }
}
