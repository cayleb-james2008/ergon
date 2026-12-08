//! Growth ideas Ergon brings on its own. Once a week it looks at the company's own numbers (the data brought
//! into the shared database) and puts at most three "Try this?" cards in front of the owner. Code builds every
//! figure on a card out of the rows themselves; the model only chooses what to look at and finds the words.
//! A yes hands the idea to the idea tests (`growth_engine::run_batch`), one test at a time so the one AI key is
//! never swamped.

use crate::auth::Role;
use crate::growth_engine::{check_clean, prepare_batch, run_batch};
use crate::sse::RunEventBus;
use crate::{measure, Config, ToolCtx};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

pub const KIND: &str = "growth_idea";
const WEEK_MS: u64 = 7 * 86_400_000;
/// Never a pile: this many ideas in any week, and no new look while this many wait unanswered.
const WEEKLY_MAX: usize = 3;
/// An idea that was offered, answered or not, is not offered again for this long.
const REPEAT_MS: u64 = 60 * 86_400_000;
/// Fewer rows than this is not a base to decide on.
const MIN_ROWS: usize = 20;
const MIN_TRY_ROWS: usize = 5;
/// The best way must beat normal by at least this share of normal; a smaller gap is noise, not an idea.
const MIN_GAIN: f64 = 0.10;
const MAX_TABLES: usize = 6;
const MAX_COLUMNS: usize = 14;
/// Pairs of columns shown per table (the ones with the widest gaps), and values shown for each.
const MAX_CROSSES: usize = 12;
const MAX_CROSS_VALUES: usize = 8;
/// A column with more different values than this is not a list of choices, so its values are not shown.
const MAX_CHOICES: usize = 15;
// shortcut: a table over this many rows is not looked at; sample it instead if a company's records are bigger.
const MAX_TABLE_ROWS: u64 = 200_000;
/// What one idea test may spend, in dollars.
const BUDGET_USD: f64 = 0.5;
/// Columns whose values are about a person are never shown to the model.
const PERSONAL: [&str; 9] = ["name", "email", "phone", "address", "ssn", "birth", "card", "iban", "password"];
/// Idea tests run one after another: each already runs its ideas side by side on the one AI key.
static TURN: Mutex<()> = Mutex::new(());
/// How many idea tests started from a card are running or waiting for their turn.
static LINE: AtomicUsize = AtomicUsize::new(0);

pub struct Owner<'a> {
    pub id: &'a str,
    pub dir: &'a Path,
    pub events: Option<&'a RunEventBus>,
}

fn state_path(root: &Path) -> std::path::PathBuf {
    crate::company_db::company_dir(root).join("growth_ideas.json")
}

fn load(root: &Path) -> Value {
    std::fs::read(state_path(root)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({"last_look_ms": 0, "ideas": []}))
}

/// Change the saved ideas under the file's own lock.
fn update<R>(root: &Path, f: impl FnOnce(&mut Value) -> R) -> R {
    let path = state_path(root);
    lock_file!(path);
    let mut s = load(root);
    let out = f(&mut s);
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(root));
    if let Err(e) = crate::tools::atomic_write_bytes_with_mode(&path, s.to_string().as_bytes(), Some(0o600)) {
        crate::logging::warn("ergon::growth_ideas", &format!("could not save: {e}"));
    }
    out
}

fn mark(root: &Path, id: &str, status: &str, extra: Value) {
    update(root, |s| {
        if let Some(i) = s["ideas"].as_array_mut().and_then(|a| a.iter_mut().find(|i| i["id"] == id)) {
            i["status"] = json!(status);
            for (k, v) in extra.as_object().into_iter().flatten() {
                i[k] = v.clone();
            }
        }
    });
}

fn round(n: f64) -> f64 {
    (n * 100.0).round() / 100.0
}

// ---------- what the model sees ----------

fn is_personal(column: &str) -> bool {
    PERSONAL.iter().any(|p| column.to_lowercase().contains(p))
}

/// A value written the same whatever its capitals, spaces or marks.
fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A column that numbers the rows (order_id, a running number) is not a figure to average.
fn is_id(column: &str, texts: &[&str], nums: &[Option<f64>]) -> bool {
    if column.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| matches!(w, "id" | "ref" | "num" | "number")) {
        return true;
    }
    let filled: Vec<f64> = texts.iter().zip(nums).filter(|(t, _)| !t.is_empty()).filter_map(|(_, n)| *n).collect();
    let (lo, hi) = filled.iter().fold((f64::MAX, f64::MIN), |(l, h), n| (l.min(*n), h.max(*n)));
    let all_different = texts.iter().filter(|t| !t.is_empty()).map(|t| plain(t)).collect::<HashSet<_>>().len() == filled.len();
    // One integer after another with hardly a gap: a running number.
    all_different && !texts.iter().any(|t| t.contains('.')) && hi - lo < 2.0 * filled.len() as f64
}

/// Where the gaps are: the average of a number column for each value of a short column, for the pairs whose
/// averages differ most. This is what lets the model point at a real difference instead of guessing at one.
fn crosses(columns: &[String], rows: &[Vec<String>]) -> Vec<Value> {
    let (mut groups, mut measures) = (Vec::new(), Vec::new());
    for i in (0..columns.len()).take(MAX_COLUMNS).filter(|&i| !is_personal(&columns[i])) {
        let texts: Vec<&str> = rows.iter().map(|r| r.get(i).map(|c| c.trim()).unwrap_or("")).collect();
        let filled = texts.iter().filter(|t| !t.is_empty()).count();
        let nums: Vec<Option<f64>> = texts.iter().map(|t| crate::import::number(t)).collect();
        let distinct = texts.iter().filter(|t| !t.is_empty()).map(|t| plain(t)).collect::<HashSet<_>>().len();
        if (2..=MAX_CROSS_VALUES).contains(&distinct) {
            groups.push((i, texts.iter().map(|t| t.to_string()).collect::<Vec<_>>()));
        }
        if filled >= MIN_ROWS && nums.iter().flatten().count() * 5 >= filled * 4 && distinct >= 2 && !is_id(&columns[i], &texts, &nums) {
            measures.push((i, nums));
        }
    }
    let mut found: Vec<(f64, Value)> = Vec::new();
    for (g, labels) in &groups {
        for (m, nums) in measures.iter().filter(|(m, _)| m != g) {
            let mut by: HashMap<String, (String, usize, f64)> = HashMap::new();
            for (label, n) in labels.iter().zip(nums).filter_map(|(l, n)| n.map(|n| (l, n))).filter(|(l, _)| !l.is_empty()) {
                let e = by.entry(plain(label)).or_insert_with(|| (label.chars().take(40).collect(), 0, 0.0));
                (e.1, e.2) = (e.1 + 1, e.2 + n);
            }
            let mut values: Vec<(String, usize, f64)> = by.into_values().filter(|v| v.1 >= MIN_TRY_ROWS).map(|(l, n, sum)| (l, n, round(sum / n as f64))).collect();
            values.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            values.truncate(MAX_CROSS_VALUES);
            let (lo, hi) = values.iter().fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v.2), h.max(v.2)));
            let mean = nums.iter().flatten().sum::<f64>() / nums.iter().flatten().count().max(1) as f64;
            if values.len() >= 2 && mean.abs() > 1e-9 {
                let (by_col, of_col) = (columns[*g].as_str(), columns[*m].as_str());
                found.push(((hi - lo) / mean.abs(), json!({"by": by_col, "average_of": of_col, "values": values.iter().map(|(l, n, a)| json!({"value": l, "rows": n, "average": a})).collect::<Vec<_>>()})));
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    found.into_iter().take(MAX_CROSSES).map(|f| f.1).collect()
}

/// One column in a few figures: a number column's range and average, or a short column's commonest values.
fn profile(name: &str, cells: &[&str]) -> Value {
    if is_personal(name) {
        return json!({"column": name, "kind": "personal, values not shown"});
    }
    let filled: Vec<&str> = cells.iter().map(|c| c.trim()).filter(|c| !c.is_empty()).collect();
    let nums: Vec<f64> = filled.iter().filter_map(|c| crate::import::number(c)).collect();
    if filled.len() >= MIN_ROWS && nums.len() * 5 >= filled.len() * 4 {
        let total: f64 = nums.iter().sum();
        let (lo, hi) = nums.iter().fold((f64::MAX, f64::MIN), |(l, h), n| (l.min(*n), h.max(*n)));
        return json!({"column": name, "kind": "number", "filled": nums.len(), "min": round(lo), "max": round(hi), "average": round(total / nums.len() as f64), "total": round(total)});
    }
    let mut seen: HashMap<String, (String, usize)> = HashMap::new();
    for c in &filled {
        let e = seen.entry(plain(c)).or_insert_with(|| (c.chars().take(40).collect(), 0));
        e.1 += 1;
    }
    // Categories are shown, people and one-off texts are not: a column of many different values may be names.
    if seen.len() > MAX_CHOICES {
        return json!({"column": name, "kind": "text", "distinct": seen.len()});
    }
    let mut top: Vec<(String, usize)> = seen.values().cloned().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    json!({"column": name, "kind": "choices", "distinct": top.len(), "filled": filled.len(), "top": top.into_iter().take(8).map(|(v, n)| json!({"value": v, "rows": n})).collect::<Vec<_>>()})
}

/// The company's tables worth a look: big enough, small enough, and not mail.
fn tables(cfg: &Config, root: &Path) -> Vec<Value> {
    let mut found: Vec<Value> = crate::import::list(root)
        .into_iter()
        .filter(|m| m["saved"]["kind"] != "outlook" && (MIN_ROWS as u64..=MAX_TABLE_ROWS).contains(&m["rows"].as_u64().unwrap_or(0)))
        .collect();
    found.sort_by_key(|m| std::cmp::Reverse(m["rows"].as_u64().unwrap_or(0)));
    found
        .iter()
        .take(MAX_TABLES)
        .filter_map(|m| {
            let source = m["source"].as_str()?;
            let (columns, rows) = measure::rows(cfg, root, Role::Admin, &json!({"source": source})).ok()?;
            let cols: Vec<Value> = columns
                .iter()
                .enumerate()
                .take(MAX_COLUMNS)
                .map(|(i, c)| profile(c, &rows.iter().map(|r| r.get(i).map(String::as_str).unwrap_or("")).collect::<Vec<_>>()))
                .collect();
            Some(json!({"table": source, "rows": rows.len(), "columns": cols, "cross": crosses(&columns, &rows)}))
        })
        .collect()
}

/// Every number in `text`, written the same way whatever its commas or trailing zeros.
fn numbers_in(text: &str) -> HashSet<String> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
        .map(|t| t.trim_matches(|c| c == '.' || c == ',').replace(',', ""))
        .filter_map(|t| t.parse::<f64>().ok().map(|n| n.to_string()))
        .collect()
}

fn system_prompt(slots: usize) -> String {
    format!(
        "You look at a company's own numbers once a week and suggest up to {slots} growth ideas worth testing. \"tables\" holds what the company's records say, worked out by code.\n\
         Rules:\n\
         - Use only the tables and columns you are given. Ergon works every figure out itself from the rows. Write no figure of your own: any number in your words must appear in \"tables\".\n\
         - \"cross\" shows where the gaps are: for a pair of columns, the average of a number column for each value of a short column. Build ideas on the widest gaps there: normal is one value (or the rows none of the ways touch) and the ways are the values that do better.\n\
         - \"left_out_last_time\", when present, says why your earlier ideas were left out: fix those faults, or reply {{\"ideas\": []}}.\n\
         - Look for money left on the table: quotes that are slow or lost, customers who go quiet, thin margins, work that takes long, no-shows. Never repeat anything in \"already_tried\".\n\
         - Each way is something the company could do differently (call before the visit, send a text first), not only a name for a group of rows. \"why\" gives the reason in one sentence and does not repeat the starting figure.\n\
         - An idea says what to improve and 2 or 3 ways to try, each a way of working that rows in one table already single out. Shape: \
         {{\"goal\": \"short plain goal\", \"why\": \"one sentence from the numbers\", \"metric_name\": \"plain name of the figure, e.g. days to pay\", \
         \"measure\": {{\"source\": \"table\", \"fn\": \"avg\", \"col\": \"a number column\"}}, \"better\": \"higher\" or \"lower\", \
         \"baseline_where\": [{{\"col\": \"column\", \"value\": \"the value of normal rows\"}}], \
         \"tries\": [{{\"say\": \"plain words\", \"where\": [{{\"col\": \"column\", \"value\": \"value\"}}]}}]}}.\n\
         - fn is avg of a number column. For a total or a count, fn is sum or count and \"per\" names a column (such as week) to work the figure out for each value of first.\n\
         - baseline_where picks the normal rows, the ones none of the ways touch ([] if every row is normal). Each way's \"where\" picks the rows where that way shows up.\n\
         - Plain words for a business owner; no code, no table names. Best idea first.\n\
         - Reply with strictly valid JSON: {{\"ideas\": [...]}}, or {{\"ideas\": []}} when the records show nothing worth trying."
    )
}

// ---------- checking what the model proposed ----------

/// An idea as the code can stand behind it: every figure worked out from the rows, or an error saying why not.
fn check(cfg: &Config, root: &Path, raw: &Value, seen: &HashSet<String>, names: &[&str]) -> Result<Value, String> {
    let text = |k: &str| check_clean(k, raw[k].as_str().unwrap_or(""));
    let (goal, why, metric) = (text("goal")?, text("why")?, text("metric_name")?);
    let m = &raw["measure"];
    let source = m["source"].as_str().filter(|s| names.contains(s)).ok_or("the measure names a table that is not there")?;
    let func = m["fn"].as_str().unwrap_or("avg");
    if func != "avg" && m["per"].as_str().is_none() {
        return Err("a total or a count needs \"per\"".into());
    }
    let mut spec = json!({"source": source, "fn": func});
    for k in ["col", "per"] {
        if let Some(v) = m[k].as_str() {
            spec[k] = json!(v);
        }
    }
    let normal = if raw["baseline_where"].is_array() { raw["baseline_where"].clone() } else { json!([]) };
    let base = measure::measure(cfg, root, Role::Admin, &spec, &normal)?;
    if base.rows < MIN_ROWS {
        return Err(format!("only {} normal rows", base.rows));
    }
    let lower = raw["better"] == "lower";
    let mut tries = Vec::new();
    for t in raw["tries"].as_array().into_iter().flatten().take(3) {
        let say = check_clean("say", t["say"].as_str().unwrap_or(""))?;
        if t["where"].as_array().is_none_or(|w| w.is_empty()) {
            continue;
        }
        let Ok(got) = measure::measure(cfg, root, Role::Admin, &spec, &measure::like_for_like(&t["where"], &normal)) else { continue };
        if got.rows < MIN_TRY_ROWS {
            continue;
        }
        tries.push(json!({"say": say, "where": t["where"], "value": got.value, "rows": got.rows, "say_where": measure::picked(&t["where"])}));
    }
    if tries.len() < 2 {
        return Err("fewer than two ways have rows to compare".into());
    }
    let gain = |t: &Value| if lower { base.value - t["value"].as_f64().unwrap_or(0.0) } else { t["value"].as_f64().unwrap_or(0.0) - base.value };
    let best = tries.iter().max_by(|a, b| gain(a).total_cmp(&gain(b))).cloned().unwrap_or_default();
    if gain(&best) <= 0.0 || gain(&best) < MIN_GAIN * base.value.abs() {
        return Err("no way is clearly better than normal in the records".into());
    }
    let shown = [goal.as_str(), why.as_str(), metric.as_str()].into_iter().chain(tries.iter().filter_map(|t| t["say"].as_str())).collect::<Vec<_>>().join(" ");
    if let Some(n) = numbers_in(&shown).into_iter().find(|n| !seen.contains(n)) {
        return Err(format!("it wrote a figure ({n}) that is not in the numbers"));
    }
    let mut tags: Vec<String> = tries.iter().flat_map(|t| t["where"].as_array().into_iter().flatten().filter_map(|f| f["col"].as_str().map(str::to_lowercase))).collect();
    tags.sort();
    tags.dedup();
    let key = format!("{source}|{func}|{}|{}", m["col"].as_str().unwrap_or(""), tags.join(","));
    Ok(json!({
        "key": key.to_lowercase(), "goal": goal, "why": why, "metric_name": metric, "spec": spec, "baseline_where": normal, "better": if lower { "lower" } else { "higher" },
        "base": {"value": base.value, "rows": base.rows}, "tries": tries, "best": best, "budget_usd": BUDGET_USD,
    }))
}

/// The card: the goal and what the number normally is (and which rows that counts), what the best way did in the records, and what the test costs.
/// Column names read as words.
fn card(idea: &Value) -> (String, Vec<Value>) {
    let (base, best) = (&idea["base"], &idea["best"]);
    let (b, v) = (base["value"].as_f64().unwrap_or(0.0), best["value"].as_f64().unwrap_or(0.0));
    let pct = if b != 0.0 { format!(" ({:.0}% {})", ((v - b) / b * 100.0).abs(), if v > b { "higher" } else { "lower" }) } else { String::new() };
    let summary = format!(
        "Normally {how} is {b} ({rows} rows{normal}). {why}\nIn your records the best way, \"{say}\", gets {v}{pct}.\nErgon compares each way properly and brings back one answer. It spends {budget} at most.",
        how = measure::in_words(&idea["spec"]),
        rows = base["rows"],
        normal = Some(measure::picked(&idea["baseline_where"])).filter(|w| !w.is_empty()).map(|w| format!(" where {w}")).unwrap_or_default(),
        why = idea["why"].as_str().unwrap_or(""),
        say = best["say"].as_str().unwrap_or(""),
        budget = format!("${:.2}", idea["budget_usd"].as_f64().unwrap_or(BUDGET_USD)),
    )
    .replace('_', " ");
    let steps = idea["tries"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(n, t)| json!({"id": format!("t{}", n + 1), "later": false, "text": format!("{}: {} over {} rows where {}", t["say"].as_str().unwrap_or(""), t["value"].as_f64().unwrap_or(0.0), t["rows"], t["say_where"].as_str().unwrap_or("")).replace('_', " ")}))
        .collect();
    (summary, steps)
}

// ---------- the weekly look ----------

/// Look at the company's numbers and put new ideas, up to the week's allowance, in front of `owner`. Without `asked`
/// it does nothing until a week has passed. `Err` says why nothing was looked at.
pub fn look(cfg: &Config, root: &Path, owner: &Owner, now: u64, asked: bool) -> Result<Vec<Value>, String> {
    if let Some(why) = crate::model_router::local_only_refusal(cfg) {
        return Err(why.to_string());
    }
    if !cfg.model_configured() {
        return Err("no AI model is set up".into());
    }
    let state = load(root);
    if !asked && now < state["last_look_ms"].as_u64().unwrap_or(0) + WEEK_MS {
        return Ok(Vec::new());
    }
    let ideas: Vec<Value> = state["ideas"].as_array().cloned().unwrap_or_default();
    let this_week = ideas.iter().filter(|i| i["offered_ms"].as_u64().unwrap_or(0) + WEEK_MS > now).count();
    let waiting = crate::records::load_decisions(owner.dir).iter().filter(|d| d["kind"] == KIND && d["status"] == "pending").count();
    let slots = WEEKLY_MAX.saturating_sub(this_week.max(waiting));
    if slots == 0 {
        return Err(format!("{WEEKLY_MAX} ideas this week already, so nothing new. Answer the ones waiting first."));
    }
    let tables = tables(cfg, root);
    if tables.is_empty() {
        return Err("there are no company records to look at yet: bring in a spreadsheet or database first".into());
    }
    // Asked again inside the week, Ergon looks again only if the records changed since.
    let snapshot = tables.iter().map(Value::to_string).collect::<Vec<_>>().join("");
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&snapshot, &mut hasher);
    let sig = std::hash::Hasher::finish(&hasher).to_string();
    if now < state["last_look_ms"].as_u64().unwrap_or(0) + WEEK_MS && state["last_sig"] == sig.as_str() {
        return Err("Ergon already looked at these records this week and found what is on your Today list. It looks again when they change.".into());
    }
    let tried: Vec<Value> = ideas.iter().filter(|i| i["status"] == "denied" || i["offered_ms"].as_u64().unwrap_or(0) + 90 * 86_400_000 > now).map(|i| json!({"goal": i["goal"], "status": i["status"]})).collect();
    let digest = json!({"tables": tables, "already_tried": tried});
    let (seen, names) = (numbers_in(&digest.to_string()), tables.iter().filter_map(|t| t["table"].as_str()).collect::<Vec<_>>());
    let mut cards: Vec<(Value, Value)> = Vec::new();
    let (mut left_out, mut valid) = (Vec::<String>::new(), 0);
    // A second try only when no idea held up: the model is told why its ideas were left out.
    for attempt in 0..2 {
        let mut ask = digest.clone();
        if !left_out.is_empty() {
            ask["left_out_last_time"] = json!(left_out);
        }
        let messages = vec![json!({"role": "system", "content": system_prompt(slots)}), json!({"role": "user", "content": ask.to_string()})];
        let (reply, _) = crate::call_model_with_usage(cfg, "ergon-growth-ideas", &messages).map_err(|e| format!("the AI did not answer: {e}"))?;
        update(root, |s| {
            s["last_look_ms"] = json!(now);
            s["last_sig"] = json!(sig);
        });
        let proposed = reply["ideas"].as_array();
        if proposed.is_none() {
            left_out = vec!["the answer was not JSON with an \"ideas\" list".into()];
        }
        for raw in proposed.into_iter().flatten() {
            if cards.len() == slots {
                break;
            }
            let mut idea = match check(cfg, root, raw, &seen, &names) {
                Ok(i) => i,
                Err(e) => {
                    crate::logging::info("ergon::growth_ideas", &format!("left out an idea: {e}"));
                    left_out.push(e);
                    continue;
                }
            };
            valid += 1;
            let key = idea["key"].as_str().unwrap_or("").to_string();
            if ideas.iter().chain(cards.iter().map(|c| &c.0)).any(|i| i["key"] == key.as_str() && (i["status"] == "denied" || i["offered_ms"].as_u64().unwrap_or(0) + REPEAT_MS > now)) {
                continue;
            }
            let id = format!("gi{now}-{}", cards.len());
            idea["id"] = json!(id);
            idea["status"] = json!("offered");
            idea["offered_ms"] = json!(now);
            let (summary, steps) = card(&idea);
            let title = format!("Try this? {}", idea["goal"].as_str().unwrap_or(""));
            let decision = crate::records::add_decision_with(owner.dir, KIND, &summary, None, "", json!({"title": title, "yes": "Yes, test it", "no": "Not now", "steps": steps, "idea_id": id}));
            crate::proactive_offers::emit_notification(owner.dir, owner.events, owner.id, KIND, &title, &summary, "decision", &decision);
            cards.push((idea, json!({"decision_id": decision, "summary": summary})));
        }
        if attempt == 1 || valid > 0 || left_out.is_empty() {
            break;
        }
    }
    update(root, |s| {
        if let Some(all) = s["ideas"].as_array_mut() {
            all.extend(cards.iter().map(|(idea, _)| idea.clone()));
        }
    });
    Ok(cards.into_iter().map(|(i, c)| json!({"idea_id": i["id"], "goal": i["goal"], "decision_id": c["decision_id"], "summary": c["summary"]})).collect())
}

// ---------- the answer ----------

/// The owner answered a "Try this?" card. A yes starts the idea test, after any test already running; a no is
/// remembered so the idea does not come back. `None` for any other kind of card.
pub fn settle(cfg: &Config, ctx: &ToolCtx, decision: &Value, approve: bool) -> Option<String> {
    if decision["kind"] != KIND {
        return None;
    }
    let (root, id) = (&ctx.root_data_dir, decision["idea_id"].as_str()?);
    if !approve {
        mark(root, id, "denied", json!({}));
        return Some("Okay. Ergon will not suggest this one again.".into());
    }
    let started = update(root, |s| {
        let i = s["ideas"].as_array_mut()?.iter_mut().find(|i| i["id"] == id)?;
        (i["status"] == "offered").then(|| {
            i["status"] = json!("started");
            i.clone()
        })
    });
    let Some(idea) = started else { return Some("Approved, but this idea was already started or is gone.".into()) };
    let ways: Vec<String> = idea["tries"].as_array().into_iter().flatten().map(|t| format!("{} (rows where {})", t["say"].as_str().unwrap_or(""), t["say_where"].as_str().unwrap_or(""))).collect();
    // The engine counts a fall as the gain when the aim was lower (days to pay, no-shows).
    let mut spec = idea["spec"].clone();
    spec["better"] = idea["better"].clone();
    let batch = prepare_batch(cfg, ctx, idea["goal"].as_str().unwrap_or(""), idea["metric_name"].as_str().unwrap_or(""), ways, idea["budget_usd"].as_f64().unwrap_or(BUDGET_USD), &spec, &idea["baseline_where"], &Value::Null);
    let batch = match batch {
        Ok(b) => b,
        Err(e) => {
            mark(root, id, "failed", json!({"note": e}));
            return Some(format!("Approved, but the test could not start: {e}"));
        }
    };
    let queued = LINE.fetch_add(1, Ordering::SeqCst) > 0;
    mark(root, id, "started", json!({"batch_id": batch.id}));
    let (cfg, ctx, id) = (cfg.clone(), ctx.clone(), id.to_string());
    std::thread::spawn(move || {
        let _turn = TURN.lock().unwrap_or_else(|p| p.into_inner());
        match run_batch(&cfg, &ctx, batch) {
            Ok(r) => mark(&ctx.root_data_dir, &id, "tested", json!({"spent_usd": r["spent_usd"], "winner_experiment_id": r["winner_experiment_id"]})),
            Err(e) => mark(&ctx.root_data_dir, &id, "failed", json!({"note": e})),
        }
        LINE.fetch_sub(1, Ordering::SeqCst);
    });
    Some(if queued {
        "Approved. Another idea test is running, so this one starts when it finishes. One card follows with what it found."
    } else {
        "Approved. Ergon is comparing these ways in your records now. One card follows with what it found."
    }
    .into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_is_shown_by_its_figures_and_a_personal_one_by_nothing() {
        let days: Vec<String> = (1..=30).map(|n| n.to_string()).collect();
        let cells: Vec<&str> = days.iter().map(String::as_str).collect();
        let p = profile("days_to_pay", &cells);
        assert_eq!((p["kind"].as_str(), p["average"].as_f64(), p["max"].as_f64()), (Some("number"), Some(15.5), Some(30.0)));
        let how: Vec<&str> = ["call", "Call ", "text", "none", ""].into_iter().cycle().take(40).collect();
        let p = profile("follow_up", &how);
        assert_eq!(p["kind"], "choices");
        assert_eq!(p["top"][0]["value"], "call", "{p}");
        assert_eq!(p["top"][0]["rows"], 16, "calls spelled two ways are one");
        assert_eq!(profile("Customer phone", &cells)["kind"], "personal, values not shown");
        let who: Vec<String> = (0..30u8).map(|n| format!("Mr {}{}", (b'a' + n / 6) as char, (b'a' + n % 6) as char)).collect();
        let p = profile("customer", &who.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((p["kind"].as_str(), p["distinct"].as_u64(), p.get("top")), (Some("text"), Some(30), None), "{p}");
    }

    #[test]
    fn the_widest_gap_between_two_columns_is_shown_and_an_id_is_not_averaged() {
        let columns: Vec<String> = ["quote_id", "channel", "days_to_pay"].map(String::from).to_vec();
        let rows: Vec<Vec<String>> = (0..40).map(|n| vec![format!("Q{}", 1000 + n), if n % 2 == 0 { "web" } else { "Phone" }.into(), if n % 2 == 0 { "20" } else { "40" }.into()]).collect();
        let found = crosses(&columns, &rows);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0]["by"].as_str(), found[0]["average_of"].as_str()), (Some("channel"), Some("days_to_pay")));
        let values: Vec<(String, f64)> = found[0]["values"].as_array().unwrap().iter().map(|v| (v["value"].as_str().unwrap().to_string(), v["average"].as_f64().unwrap())).collect();
        assert_eq!(values, [("Phone".to_string(), 40.0), ("web".to_string(), 20.0)]);
        // Prices with cents, each one different, are still figures to average.
        let priced: Vec<Vec<String>> = (0..40).map(|n| vec![if n % 2 == 0 { "web" } else { "phone" }.into(), format!("{}.{:02}", 50 + n * 3 % 17, n * 7 % 100)]).collect();
        let found = crosses(&["channel".to_string(), "total".to_string()], &priced);
        assert_eq!(found.len(), 1, "{found:?}");
    }

    #[test]
    fn a_figure_must_be_one_the_numbers_hold() {
        let seen = numbers_in(r#"{"average": 41.30, "rows": 412, "top": [{"value": "net 30"}]}"#);
        let bad = |t: &str| numbers_in(t).into_iter().find(|n| !seen.contains(n));
        assert_eq!(bad("Quotes take 41.3 days on average, 412 of them"), None);
        assert_eq!(bad("Calls cut it by 25 days"), Some("25".into()));
        assert_eq!(bad("Customers on net 30 pay late"), None);
        assert_eq!(bad("It is 1,000 rows"), Some("1000".into()));
    }
}
