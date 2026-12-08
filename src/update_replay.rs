//! Tries a new build on the company's own recent work before it replaces the running one.
//!
//! The box copies itself (a backup restored into a scratch folder: no vault key, so no stored secret opens there),
//! starts the new build on that copy with `ERGON_REPLAY_COPY=1` (no mail, no schedulers, no updates, only the AI is
//! reachable) and gives it the company's last finished tasks, as the people who ran them. A task counts as worse only
//! when the new build fails it every time (three tries) and the running build, tried the same way on a second copy, still does it:
//! whatever cannot be reproduced on a copy (live connectors, today's data) fails both builds and is left out.
//!
//! "Worse" is judged by what the recorded run left behind, with no second model: it finished, its reply is readable,
//! it made the kinds of file the recorded run made, and its reply carries the figures the recorded summary carried.

use crate::server::LiveModelConfig;
use crate::{backup, records};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Finished tasks tried per check, and the fewest worth trying: a new company has no history to test on.
pub const WANT: usize = 20;
pub const MIN: usize = 3;
/// Kept mistakes (docs/SELF-IMPROVEMENT.md, "Mistakes kept as tests") tried on top of the recent tasks, most repeated first.
const MISTAKES: usize = 4;
const WORKERS: usize = 2;
/// A task is tried this many times on the new build before it counts against it: a real regression fails every time, an AI that
/// merely does a task differently each time does not.
const NEW_TRIES: usize = 3;
/// A task the new build fails every time counts against it only when the running build does it fine twice in at most three
/// tries: one lucky try on a task the AI does only now and then must not hold a clean version back.
const OLD_TRIES: usize = 3;
const OLD_PASSES: usize = 2;
const DEADLINE: Duration = Duration::from_secs(10 * 60);
const ONE_TASK: Duration = Duration::from_secs(240);
const START_WITHIN: Duration = Duration::from_secs(90);
/// How many of the tasks that came out fine are tried again on the running build, to compare what each cost.
const COST_SAMPLE: usize = 8;
/// Fewer pairs than this say nothing about cost.
const COST_MIN: usize = 4;
/// The comparison has time of its own after the tasks are done: on a busy AI the tasks alone can use all of the
/// ten minutes, and a comparison that only gets what is left would never run when it matters.
const COST_TIME: Duration = Duration::from_secs(3 * 60);
/// What shapes a model call stays as on the box; everything else of the box's settings is dropped for the copy.
const KEEP_ENV: [&str; 7] = ["ERGON_MODEL_PROTOCOL", "ERGON_MODEL_TIMEOUT_SECS", "ERGON_MODEL_PATIENCE_SECS", "ERGON_REASONING_EFFORT", "ERGON_JSON_MODE", "ERGON_MODEL_CONCURRENCY", "ERGON_ADVISOR_MODEL_ID"];

#[derive(Clone, Debug, PartialEq)]
pub struct Case {
    pub person: String,
    pub task: String,
    pub summary: String,
    pub files: Vec<String>,
    /// The figures in the files that run left behind, as they are now.
    pub made: BTreeSet<String>,
    /// How many bytes those files hold, as they are now.
    pub bytes: u64,
    /// A kept mistake: its request is the task and these checks must hold for the reply; there is no recorded run.
    pub checks: Vec<Value>,
}

impl Case {
    /// Three plain words for the one line an admin reads ("quote acme order").
    fn family(&self) -> String {
        crate::quality_bar::task_family_key(&self.task).replace('-', " ")
    }
}

#[derive(Debug, PartialEq)]
pub struct Report {
    pub tried: usize,
    /// Model calls and tokens spent on the copies, all tries and both builds.
    pub calls: u64,
    pub tokens: u64,
    /// (what the task was, what went wrong)
    pub worse: Vec<(String, &'static str)>,
    /// Failed on both builds, so nothing to blame on the new one.
    pub same: usize,
    pub secs: u64,
    /// What the same tasks cost on the new build against the running build, when enough of them could be compared.
    pub cost: Option<CostCheck>,
}

/// New against running, summed over the tasks both did fine: how many times as much.
#[derive(Debug, PartialEq)]
pub struct CostCheck {
    pub pairs: usize,
    pub steps: f64,
    pub tokens: f64,
    pub time: f64,
    /// "needed about 2.1× as many steps as" and so on, when clearly more.
    pub why: Option<String>,
}

impl Report {
    /// The plain reason it costs clearly more, if it does.
    pub fn costlier(&self) -> Option<&str> {
        self.cost.as_ref().and_then(|c| c.why.as_deref())
    }

    pub fn line(&self) -> String {
        if self.worse.is_empty() {
            return match self.costlier() {
                Some(why) => format!("Tried on {} of your recent tasks: the answers held up, but the new version {why} the one you run now on the same tasks.", self.tried),
                None => format!("Tried on {} of your recent tasks: none got worse.", self.tried),
            };
        }
        let mut names: Vec<String> = Vec::new();
        for (n, why) in &self.worse {
            if !names.iter().any(|x| x.starts_with(&format!("{n} ("))) {
                names.push(format!("{n} ({why})"));
            }
        }
        format!("{} of {} recent tasks got worse: {}.", self.worse.len(), self.tried, names.join(", "))
    }
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// Nothing to try it on.
    Skipped,
    Done(Report),
    /// The check itself could not be run; the plain reason.
    Failed(String),
}

/// Asking Ergon to update itself is not work to repeat on a copy.
fn about_updating(task: &str) -> bool {
    let t = task.to_lowercase();
    t.contains("ergon") && ["update", "upgrade", "install", "version"].iter().any(|w| t.contains(w))
}

/// The company's newest finished tasks, one per distinct request, newest first.
pub fn pick_cases(data_dir: &Path, want: usize) -> Vec<Case> {
    let mut all: Vec<(u64, Case)> = Vec::new();
    for dir in std::fs::read_dir(data_dir.join("people")).into_iter().flatten().flatten() {
        let person = dir.file_name().to_string_lossy().to_string();
        for e in records::load_work(&dir.path()) {
            let (task, summary) = (e["task"].as_str().unwrap_or("").trim(), e["summary"].as_str().unwrap_or("").trim());
            // A long task is a pasted document, and a goal's task carries run-time rules: neither is a request to repeat.
            if e["finished"] != true || task.is_empty() || summary.is_empty() || task.len() > 1500 || task.contains("(Tracked goal") || about_updating(task) {
                continue;
            }
            let files: Vec<String> = e["files"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect();
            let made = figures_in(&dir.path().join("workspace"), &files);
            let bytes = bytes_in(&dir.path().join("workspace"), &files);
            all.push((e["ts"].as_u64().unwrap_or(0), Case { person: person.clone(), task: task.to_string(), summary: summary.to_string(), files, made, bytes, checks: Vec::new() }));
        }
    }
    all.sort_by_key(|(ts, _)| std::cmp::Reverse(*ts));
    let mut seen = BTreeSet::new();
    all.into_iter().map(|(_, c)| c).filter(|c| seen.insert(c.task.to_lowercase())).take(want).collect()
}

/// What one try of a task left behind.
#[derive(Debug, Default)]
pub struct Run {
    pub finished: bool,
    pub reply: String,
    pub files: Vec<String>,
    /// The figures in those files, read back from the copy.
    pub made: BTreeSet<String>,
    pub bytes: u64,
    pub cost: Cost,
}

/// What one try took: model calls, tokens, and the milliseconds the build spent itself, which leaves out the wait for the AI
/// (how busy the shared AI line is says nothing about the build).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cost {
    pub calls: u64,
    pub tokens: u64,
    pub ms: u64,
}

/// The cost of one chat turn from the thread it ended with, and how long the turn took in all.
fn cost_of(thread: &Value, wall_ms: u64) -> Cost {
    let n = |k: &str| thread["usage"][k].as_u64().unwrap_or(0);
    Cost { calls: n("calls"), tokens: n("total_tokens").max(n("prompt_tokens") + n("completion_tokens")), ms: wall_ms.saturating_sub(n("latency_ms")) }
}

/// Numbers that carry meaning: money and counts of three digits or more, with a decimal part or not. Small counts
/// and years say little and are ignored. "$1,250.00" and "1250" are the same figure.
pub fn figures(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == ',' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())) || (chars[i] == '.' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()))) {
            i += 1;
        }
        let raw: String = chars[start..i].iter().filter(|c| **c != ',').collect();
        let (whole, frac) = raw.split_once('.').unwrap_or((&raw, ""));
        let frac = frac.trim_end_matches('0');
        let year = frac.is_empty() && whole.len() == 4 && (1990..=2100).contains(&whole.parse::<u32>().unwrap_or(0));
        let dated = (start > 0 && matches!(chars[start - 1], '-' | '/' | ':')) || chars.get(i).is_some_and(|c| matches!(c, '-' | '/' | ':'));
        if (whole.len() >= 3 || !frac.is_empty()) && !year && !dated {
            out.insert(if frac.is_empty() { whole.to_string() } else { format!("{whole}.{frac}") });
        }
    }
    out
}

/// The figures in the small text files a task left in a person's workspace. A file that cannot be read as text says nothing.
fn figures_in(workspace: &Path, files: &[String]) -> BTreeSet<String> {
    let readable = |f: &&String| Path::new(f.as_str()).is_relative() && !f.contains("..");
    files.iter().filter(readable).filter_map(|f| {
        let path = workspace.join(f);
        (path.metadata().ok()?.len() <= 256 * 1024).then(|| std::fs::read_to_string(path).ok()).flatten()
    }).flat_map(|text| figures(&text)).collect()
}

/// How many bytes the files a task left in a person's workspace hold.
fn bytes_in(workspace: &Path, files: &[String]) -> u64 {
    files.iter().filter(|f| Path::new(f.as_str()).is_relative() && !f.contains("..")).filter_map(|f| workspace.join(f).metadata().ok()).map(|m| m.len()).sum()
}

fn kinds(files: &[String]) -> BTreeSet<String> {
    files.iter().map(|f| Path::new(f).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()).collect()
}

/// Why this try is worse than the recorded run, or `None` when it holds up.
pub fn why_worse(case: &Case, run: &Run) -> Option<&'static str> {
    let reply = run.reply.trim();
    if !run.finished || reply.is_empty() {
        return Some("did not finish");
    }
    if reply.starts_with('{') || reply.contains("\"tool\"") || reply.contains("DSML") {
        return Some("unreadable reply");
    }
    if !kinds(&case.files).is_subset(&kinds(&run.files)) {
        return Some("left out a file");
    }
    // A file cut short (a save that lost its lines) keeps its kind and may keep its figures. Prose varies a lot in length
    // from one run to the next, so only under a quarter of its size counts.
    if case.bytes >= 400 && run.bytes * 4 < case.bytes {
        return Some("a file came back cut short");
    }
    let (want, got) = (figures(&case.summary), figures(reply));
    if !want.is_subset(&got) {
        return Some("different figures");
    }
    if !case.made.is_subset(&run.made) {
        return Some("lost figures in a file");
    }
    if case.checks.iter().any(|k| !crate::improve::check(k, reply)) {
        return Some("a kept mistake came back");
    }
    None
}

// ------------------------------------------------------------------ the copy

/// A server of one build, running on its own copy of the company.
struct Replica {
    child: Child,
    port: u16,
    dir: PathBuf,
    /// person id → (username, password); set once, before the server starts.
    people: HashMap<String, (String, String)>,
    cookies: Mutex<HashMap<String, String>>,
    agent: ureq::Agent,
    /// Model calls and tokens used so far.
    spent: (AtomicU64, AtomicU64),
}

impl Drop for Replica {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> Option<u16> {
    std::net::TcpListener::bind("127.0.0.1:0").ok()?.local_addr().ok().map(|a| a.port())
}

impl Replica {
    /// Restores `zip` into `dir`, gives each person a password known only here, starts `exe` on it and waits until it answers.
    fn start(exe: &Path, zip: &Path, dir: &Path, model: &LiveModelConfig, persons: &[String]) -> Result<Replica, String> {
        backup::restore_backup(zip, dir, false).map_err(|e| format!("a copy of your data could not be made: {e}"))?;
        let auth = crate::auth::AuthStore::load(dir);
        let mut people = HashMap::new();
        for p in persons {
            if let Some(u) = auth.list_users().into_iter().find(|u| &u.person_id == p && !u.disabled) {
                let pw: String = crate::tripwire::random_bytes(16).iter().map(|b| format!("{b:02x}")).collect();
                auth.set_password_cli(&u.username, &pw).map_err(|e| format!("a copy of your data could not be opened: {e}"))?;
                people.insert(p.clone(), (u.username, pw));
            }
        }
        let port = free_port().ok_or("no free port on this computer")?;
        let log = std::fs::File::create(dir.with_extension("log")).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(exe);
        cmd.args(["--no-open", "--host", "127.0.0.1", "--port", &port.to_string(), "--data"]).arg(dir);
        for (k, _) in std::env::vars() {
            if k.starts_with("ERGON_") && !KEEP_ENV.contains(&k.as_str()) {
                cmd.env_remove(k);
            }
        }
        cmd.env("ERGON_REPLAY_COPY", "1").env("ERGON_NO_OPEN", "1").env("ERGON_LOG_STDERR", "0").env("ERGON_MODEL_BASE_URL", &model.model_base_url).env("ERGON_MODEL_ID", &model.model_id);
        if let Some(key) = &model.api_key {
            cmd.env("ERGON_MODEL_API_KEY", key);
        }
        cmd.stdin(Stdio::null()).stdout(log.try_clone().map_err(|e| e.to_string())?).stderr(log);
        let child = crate::update::spawn_retrying_busy(&mut cmd).map_err(|e| format!("the version could not start on this computer: {e}"))?;
        let agent = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(5)).redirects(0).build();
        let mut me = Replica { child, port, dir: dir.to_path_buf(), people, cookies: Mutex::new(HashMap::new()), agent, spent: Default::default() };
        let t = Instant::now();
        while t.elapsed() < START_WITHIN {
            if me.agent.get(&me.url("/api/health")).timeout(Duration::from_secs(3)).call().is_ok() {
                return Ok(me);
            }
            if me.child.try_wait().is_ok_and(|s| s.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        Err("the version did not start on a copy of your data".to_string())
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn post(&self, path: &str, cookie: Option<&str>, body: &Value, limit: Duration) -> Result<Value, String> {
        let mut r = self.agent.post(&self.url(path)).timeout(limit).set("Origin", &format!("http://127.0.0.1:{}", self.port));
        if let Some(c) = cookie {
            r = r.set("Cookie", c);
        }
        r.send_json(body.clone()).map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())
    }

    /// One task, as the person who ran it, in a new thread. Whatever it leaves is read back from that person's own records.
    fn run(&self, case: &Case) -> Result<Run, String> {
        let cookie = match self.people.get(&case.person) {
            Some((user, pw)) => {
                let mut jar = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
                if !jar.contains_key(user) {
                    let token = self.post("/api/auth/login", None, &json!({"username": user, "password": pw}), Duration::from_secs(30))?;
                    jar.insert(user.clone(), format!("ergon_session={}", token["token"].as_str().ok_or("sign-in on the copy failed")?));
                }
                jar.get(user).cloned()
            }
            // No accounts at all: the one local person, unsigned.
            None if self.people.is_empty() => None,
            None => return Err("this person has no sign-in".to_string()),
        };
        let started = records::now_millis();
        let thread = self.post("/api/chat", cookie.as_deref(), &json!({"message": case.task}), ONE_TASK)?;
        let cost = cost_of(&thread, records::now_millis().saturating_sub(started));
        self.spent.0.fetch_add(cost.calls, Ordering::Relaxed);
        self.spent.1.fetch_add(cost.tokens, Ordering::Relaxed);
        let reply = thread["messages"].as_array().into_iter().flatten().rev().find(|m| m["role"] == "assistant").and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
        let entry = records::load_work(&self.dir.join("people").join(&case.person)).into_iter().rev().find(|e| e["ts"].as_u64().unwrap_or(0) >= started && e["thread_id"] == thread["id"]);
        let files: Vec<String> = entry.as_ref().and_then(|e| e["files"].as_array()).into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect();
        let workspace = self.dir.join("people").join(&case.person).join("workspace");
        let (made, bytes) = (figures_in(&workspace, &files), bytes_in(&workspace, &files));
        Ok(Run { finished: entry.as_ref().is_some_and(|e| e["finished"] == true), reply, files, made, bytes, cost })
    }
}

/// Removes the scratch folder however the check ends.
struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

enum Verdict {
    /// What the try that came out fine took.
    Fine(Cost),
    Worse(&'static str),
    /// Fails on the running build too, so there is nothing to blame on the new one.
    Same,
    /// The running build could not be started to compare with.
    Stuck(String),
}

/// Whether the running build does a task fine often enough to blame the new build for failing it: `OLD_PASSES` passes within
/// `OLD_TRIES` tries, stopping as soon as that is settled either way.
fn old_does_it(mut passes: impl FnMut() -> bool) -> bool {
    let (mut ok, mut failed) = (0, 0);
    while ok < OLD_PASSES && failed <= OLD_TRIES - OLD_PASSES {
        if passes() { ok += 1 } else { failed += 1 }
    }
    ok >= OLD_PASSES
}

/// A task is tried up to three times on the new build; one that fails every time is tried on the running build too.
fn judge(case: &Case, new: &Replica, old: &OnceLock<Result<Replica, String>>, start_old: &dyn Fn() -> Result<Replica, String>) -> Verdict {
    let mut why = "did not finish";
    for _ in 0..NEW_TRIES {
        match new.run(case) {
            Ok(r) => match why_worse(case, &r) {
                None => return Verdict::Fine(r.cost),
                Some(w) => why = w,
            },
            Err(_) => why = "did not finish",
        }
    }
    match old.get_or_init(start_old) {
        Err(e) => Verdict::Stuck(e.clone()),
        Ok(c) if old_does_it(|| c.run(case).is_ok_and(|r| why_worse(case, &r).is_none())) => Verdict::Worse(why),
        Ok(_) => Verdict::Same,
    }
}

/// `pairs` is (new, old) per task. More is clear only when the sums, at least a third of the tasks one by one (a fault in
/// saving touches only the tasks that save) and a floor all agree, so one slow or chatty try (a busy AI, a long answer)
/// cannot hold a version back. Returns how many times as much.
fn clearly_more(pairs: &[(f64, f64)], ratio: f64, floor: f64) -> Option<f64> {
    let (new, old) = pairs.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
    if pairs.len() < COST_MIN || old <= 0.0 {
        return None;
    }
    let up = pairs.iter().filter(|(n, o)| n / o.max(1.0) >= ratio).count();
    (new / old >= ratio && new - old >= floor && up * 3 >= pairs.len()).then_some(new / old)
}

/// What the tasks the new build did fine cost there, against the same tasks on the running build. With fewer than `COST_MIN`
/// comparable tasks (no time, the running build failing them) it says how many there were and holds nothing; `None` when it
/// could not be tried at all.
fn compare_cost(fine: &[(usize, Cost)], cases: &[Case], old: &OnceLock<Result<Replica, String>>, start_old: &dyn Fn() -> Result<Replica, String>) -> Option<CostCheck> {
    let sample: Vec<&(usize, Cost)> = fine.iter().take(COST_SAMPLE).collect();
    if sample.len() < COST_MIN {
        return None;
    }
    let until = Instant::now() + COST_TIME;
    let Ok(old) = old.get_or_init(start_old) else { return None };
    let queue = Mutex::new(sample.into_iter().rev().collect::<Vec<_>>());
    let pairs: Mutex<Vec<(Cost, Cost)>> = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(|| {
                while Instant::now() < until {
                    let Some(&(i, new)) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop() else { return };
                    // A task the running build cannot do either says nothing about cost.
                    if let Ok(r) = old.run(&cases[i]) {
                        if why_worse(&cases[i], &r).is_none() {
                            pairs.lock().unwrap_or_else(|e| e.into_inner()).push((new, r.cost));
                        }
                    }
                }
            });
        }
    });
    let pairs = pairs.into_inner().unwrap_or_else(|e| e.into_inner());
    let each = |f: fn(&Cost) -> u64| pairs.iter().map(|(n, o)| (f(n) as f64, f(o) as f64)).collect::<Vec<_>>();
    let (steps, tokens, time) = (each(|c| c.calls), each(|c| c.tokens), each(|c| c.ms));
    let sum = |v: &[(f64, f64)]| {
        let (n, o) = v.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
        if o > 0.0 { n / o } else { 0.0 }
    };
    let why = clearly_more(&steps, 1.5, 8.0).map(|x| format!("needed about {x:.1}× as many steps as"))
        .or_else(|| clearly_more(&tokens, 1.5, 40_000.0).map(|x| format!("used about {x:.1}× as much AI as")))
        .or_else(|| clearly_more(&time, 2.5, 60_000.0).map(|x| format!("spent about {x:.1}× as long working (not counting the wait for the AI) as")));
    Some(CostCheck { pairs: pairs.len(), steps: sum(&steps), tokens: sum(&tokens), time: sum(&time), why })
}

/// The kept mistakes that can be run again, as tasks for `person` (their requests are already scrubbed of names and amounts).
fn mistake_cases(data_dir: &Path, person: &str) -> Vec<Case> {
    crate::improve::mistakes::runnable_in(data_dir)
        .into_iter()
        .take(MISTAKES)
        .map(|c| Case { person: person.to_string(), task: c["request"].as_str().unwrap_or("").to_string(), summary: String::new(), files: Vec::new(), made: BTreeSet::new(), bytes: 0, checks: c["checks"].as_array().cloned().unwrap_or_default() })
        .collect()
}

/// Recent tasks of people who can be signed in on the copy (or of the one local person, when there are no accounts).
fn replayable(data_dir: &Path) -> Vec<Case> {
    let users = crate::auth::AuthStore::load(data_dir).list_users();
    let active = std::fs::read(data_dir.join("people.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v["active"].as_str().map(str::to_string));
    let mut cases = pick_cases(data_dir, WANT * 5);
    cases.retain(|c| if users.is_empty() { active.as_deref() == Some(c.person.as_str()) } else { users.iter().any(|u| u.person_id == c.person && !u.disabled) });
    cases.truncate(WANT);
    cases
}

/// Whether there is enough finished work to try a new version on.
pub fn has_history(data_dir: &Path) -> bool {
    replayable(data_dir).len() >= MIN
}

/// Tells the weekly page and the team that a version was held back. Counts and reasons only: no task, name or amount.
pub fn report_held(data_dir: &Path, version: &str, r: &Report) {
    let mut reasons: Vec<(&str, usize)> = Vec::new();
    for (_, why) in &r.worse {
        match reasons.iter_mut().find(|(w, _)| w == why) {
            Some((_, n)) => *n += 1,
            None => reasons.push((why, 1)),
        }
    }
    let reasons = reasons.iter().map(|(w, n)| format!("{w} {n}")).collect::<Vec<_>>().join(", ");
    let (line, title) = match r.costlier() {
        Some(why) if r.worse.is_empty() => (format!("version {version} was not installed because it {why} the running version on the same {} recent tasks", r.tried), format!("Version {version} costs clearly more than the running version")),
        _ => (format!("version {version} was not installed because {} of {} recent tasks got worse ({reasons})", r.worse.len(), r.tried), format!("Version {version} made {} of {} recent tasks worse", r.worse.len(), r.tried)),
    };
    crate::improve::update_held(data_dir, version, &line);
    if let Some(a) = crate::auth::AuthStore::load(data_dir).list_users().into_iter().find(|u| u.role.is_admin() && !u.disabled) {
        let args = json!({"title": title, "category": "software", "severity": "high", "filed_by": "agent",
            "description": format!("{line}. Found by trying it on a copy of the company's data before installing; no task text is included."), "include_diagnostics": false, "idempotency_key": format!("update-held-{version}")});
        let _ = crate::support_tickets::create_ticket(data_dir, &data_dir.join("people").join(&a.person_id), &a.person_id, &a.display_name, &args);
    }
}

/// Tries `new` on the company's recent finished tasks, as against `old` (the build that is running).
/// `progress(done, of)` is called as tasks finish.
pub fn check(old: &Path, new: &Path, data_dir: &Path, model: &LiveModelConfig, progress: &(dyn Fn(usize, usize) + Sync)) -> Outcome {
    let mut cases = replayable(data_dir);
    if cases.len() < MIN {
        return Outcome::Skipped;
    }
    let who = cases[0].person.clone();
    cases.extend(mistake_cases(data_dir, &who));
    let started = Instant::now();
    let scratch = Scratch(data_dir.join("update-check"));
    let _ = std::fs::remove_dir_all(&scratch.0);
    let zip = scratch.0.join("copy.zip");
    if let Err(e) = std::fs::create_dir_all(&scratch.0).map_err(|e| e.to_string()).and_then(|_| backup::build_backup_archive(data_dir, &[], &zip).map(|_| ())) {
        return Outcome::Failed(format!("your data could not be copied to try on: {e}"));
    }
    let mut persons: Vec<String> = cases.iter().map(|c| c.person.clone()).collect();
    persons.sort();
    persons.dedup();
    let fresh = match Replica::start(new, &zip, &scratch.0.join("new"), model, &persons) {
        Ok(c) => c,
        Err(e) => return Outcome::Failed(e),
    };
    // The running build gets a copy of its own only if a task needs it, or to compare what the tasks cost.
    let before = OnceLock::new();
    let start_old = || Replica::start(old, &zip, &scratch.0.join("old"), model, &persons);
    let queue: Mutex<Vec<(usize, &Case)>> = Mutex::new(cases.iter().enumerate().rev().collect());
    let results: Mutex<Vec<(usize, Verdict)>> = Mutex::new(Vec::new());
    progress(0, cases.len());
    std::thread::scope(|s| {
        for _ in 0..WORKERS {
            s.spawn(|| {
                while started.elapsed() < DEADLINE {
                    let Some((i, case)) = queue.lock().unwrap_or_else(|e| e.into_inner()).pop() else { return };
                    let verdict = judge(case, &fresh, &before, &start_old);
                    let mut done = results.lock().unwrap_or_else(|e| e.into_inner());
                    done.push((i, verdict));
                    progress(done.len(), cases.len());
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = results.iter().find_map(|(_, v)| if let Verdict::Stuck(e) = v { Some(e.clone()) } else { None }) {
        return Outcome::Failed(format!("the version you run now could not be started to compare with: {e}"));
    }
    // Out of time with most tasks not run, or nothing worked on either build: the check says nothing.
    if results.len() * 2 < cases.len() {
        return Outcome::Failed("there was not time to try enough of your recent tasks".to_string());
    }
    if results.iter().all(|(_, v)| matches!(v, Verdict::Same)) {
        return Outcome::Failed("none of your recent tasks could be run on a copy, so the AI may not be reachable".to_string());
    }
    let worse: Vec<(String, &'static str)> = results.iter().filter_map(|(i, v)| if let Verdict::Worse(why) = v { Some((cases[*i].family(), *why)) } else { None }).collect();
    // A version that is already held for its answers is not tried again for what it costs.
    let cost = if worse.is_empty() {
        let mut fine: Vec<(usize, Cost)> = results.iter().filter_map(|(i, v)| if let Verdict::Fine(c) = v { Some((*i, *c)) } else { None }).collect();
        fine.sort_by_key(|(i, _)| *i);
        compare_cost(&fine, &cases, &before, &start_old)
    } else {
        None
    };
    let spent = |r: &Replica| (r.spent.0.load(Ordering::Relaxed), r.spent.1.load(Ordering::Relaxed));
    let (a, b) = (spent(&fresh), before.get().and_then(|r| r.as_ref().ok().map(spent)).unwrap_or_default());
    Outcome::Done(Report { tried: results.len(), calls: a.0 + b.0, tokens: a.1 + b.1, worse, same: results.iter().filter(|(_, v)| matches!(v, Verdict::Same)).count(), secs: started.elapsed().as_secs(), cost })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(task: &str, summary: &str, files: &[&str]) -> Case {
        Case { person: "ada".into(), task: task.into(), summary: summary.into(), files: files.iter().map(|f| f.to_string()).collect(), made: BTreeSet::new(), bytes: 0, checks: Vec::new() }
    }

    fn run(reply: &str, files: &[&str]) -> Run {
        Run { finished: true, reply: reply.into(), files: files.iter().map(|f| f.to_string()).collect(), made: BTreeSet::new(), bytes: 0, cost: Cost::default() }
    }

    #[test]
    fn figures_are_money_and_big_counts_not_years_dates_or_small_counts() {
        let f = figures("Total $1,250.00 for order 1042 on 2026-12-07, 3 lines, due 2027, rate 4.50%, 12/11");
        assert_eq!(f.into_iter().collect::<Vec<_>>(), vec!["1042", "1250", "4.5"]);
        assert_eq!(figures("1250.5 and 1,250.50"), BTreeSet::from(["1250.5".to_string()]));
    }

    #[test]
    fn a_try_is_worse_when_it_stops_short_garbles_drops_a_file_or_changes_a_figure() {
        let c = case("Total jan.csv", "Saved vendor-totals.csv, Acme $449.99", &["vendor-totals.csv"]);
        assert_eq!(why_worse(&c, &run("Acme owes $449.99.", &["vendor-totals.csv"])), None);
        assert_eq!(why_worse(&c, &run("Acme owes 449.990.", &["totals.csv"])), None, "another name, same kind of file");
        assert_eq!(why_worse(&c, &Run { finished: false, ..run("Acme owes $449.99.", &["a.csv"]) }), Some("did not finish"));
        assert_eq!(why_worse(&c, &run("", &["a.csv"])), Some("did not finish"));
        assert_eq!(why_worse(&c, &run("{\"tool\": \"write_file\"}", &["a.csv"])), Some("unreadable reply"));
        assert_eq!(why_worse(&c, &run("Acme owes $449.99.", &[])), Some("left out a file"));
        assert_eq!(why_worse(&c, &run("Acme owes $449.89.", &["a.csv"])), Some("different figures"));
        assert_eq!(why_worse(&case("Who", "Cedar", &[]), &run("Cedar Freight", &[])), None, "a plain answer needs no file or figure");
    }

    #[test]
    fn a_file_that_comes_back_far_smaller_is_worse_even_when_its_kind_and_the_reply_are_fine() {
        let c = Case { bytes: 1000, ..case("Total jan.csv", "Saved totals.csv, Acme $449.99", &["totals.csv"]) };
        let got = |bytes| Run { bytes, ..run("Acme owes $449.99.", &["totals.csv"]) };
        assert_eq!(why_worse(&c, &got(200)), Some("a file came back cut short"));
        assert_eq!(why_worse(&c, &got(400)), None, "a summary can run to half the length from one run to the next");
        let small = Case { bytes: 300, ..c };
        assert_eq!(why_worse(&small, &got(10)), None, "a small file says little");
    }

    #[test]
    fn a_file_that_comes_back_without_its_figures_is_worse_even_when_the_reply_is_fine() {
        let ws = std::env::temp_dir().join(format!("replay-made-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&ws);
        std::fs::create_dir_all(ws.join("q")).unwrap();
        std::fs::write(ws.join("q/totals.csv"), "vendor,total\nAcme,449.99\nBolt,200.00\n").unwrap();
        std::fs::write(ws.join("pic.png"), [0xff, 0xfe, 0x00]).unwrap();
        let made = figures_in(&ws, &["q/totals.csv".into(), "pic.png".into(), "../q/totals.csv".into(), "/etc/passwd".into(), "gone.csv".into()]);
        assert_eq!(made.into_iter().collect::<Vec<_>>(), vec!["200", "449.99"], "text files only, inside the workspace");
        let mut c = case("Total", "Saved totals.csv", &["totals.csv"]);
        c.made = BTreeSet::from(["200".to_string(), "449.99".to_string()]);
        let mut r = run("Saved totals.csv", &["totals.csv"]);
        r.made = BTreeSet::from(["449.99".to_string()]);
        assert_eq!(why_worse(&c, &r), Some("lost figures in a file"));
        r.made = BTreeSet::from(["200".to_string(), "449.99".to_string(), "99".to_string()]);
        assert_eq!(why_worse(&c, &r), None, "more figures is not worse");
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn a_kept_mistake_is_worse_when_its_check_fails_on_the_reply() {
        let mut c = case("Total the invoices", "", &[]);
        c.checks = vec![json!({"type": "readable"}), json!({"type": "no_give_up"})];
        assert_eq!(why_worse(&c, &run("Here are the totals.", &[])), None);
        assert_eq!(why_worse(&c, &run("I got stuck, so I stopped.", &[])), Some("a kept mistake came back"));
        assert_eq!(why_worse(&c, &run("Result: <tool_call>", &[])), Some("a kept mistake came back"));
    }

    #[test]
    fn the_line_names_each_kind_of_task_once() {
        let r = Report { tried: 20, calls: 0, tokens: 0, worse: vec![("quote acme".into(), "different figures"), ("quote acme".into(), "did not finish"), ("follow up".into(), "left out a file")], same: 1, secs: 90, cost: None };
        assert_eq!(r.line(), "3 of 20 recent tasks got worse: quote acme (different figures), follow up (left out a file).");
        assert_eq!(Report { tried: 5, calls: 0, tokens: 0, worse: vec![], same: 0, secs: 1, cost: None }.line(), "Tried on 5 of your recent tasks: none got worse.");
        let slow = CostCheck { pairs: 8, steps: 2.14, tokens: 1.9, time: 1.2, why: Some("needed about 2.1× as many steps as".into()) };
        let r = Report { tried: 20, calls: 0, tokens: 0, worse: vec![], same: 0, secs: 1, cost: Some(slow) };
        assert_eq!(r.line(), "Tried on 20 of your recent tasks: the answers held up, but the new version needed about 2.1× as many steps as the one you run now on the same tasks.");
        let fine = CostCheck { pairs: 8, steps: 1.1, tokens: 1.0, time: 0.9, why: None };
        assert_eq!(Report { cost: Some(fine), ..r }.line(), "Tried on 20 of your recent tasks: none got worse.");
    }

    #[test]
    fn more_cost_is_clear_only_when_the_sum_a_third_of_the_tasks_and_the_floor_agree() {
        let pairs = |v: &[(u64, u64)]| v.iter().map(|(n, o)| (*n as f64, *o as f64)).collect::<Vec<_>>();
        // Twice the steps on every task.
        assert!(clearly_more(&pairs(&[(10, 5), (8, 4), (12, 6), (10, 5)]), 1.5, 8.0).is_some_and(|x| (x - 2.0).abs() < 1e-9));
        // A bit more everywhere (1.2x) is noise, not a regression.
        assert_eq!(clearly_more(&pairs(&[(6, 5), (5, 4), (7, 6), (6, 5)]), 1.5, 8.0), None);
        // One task that went badly (a busy AI) moves the sum but is not a third of the tasks.
        assert_eq!(clearly_more(&pairs(&[(40, 5), (4, 4), (6, 6), (5, 5)]), 1.5, 8.0), None);
        // A fault in saving: the tasks that save need far more, the others are untouched, so the typical task looks fine.
        assert!(clearly_more(&pairs(&[(20, 5), (18, 6), (5, 5), (6, 6), (5, 5), (4, 4)]), 1.5, 8.0).is_some_and(|x| (x - 58.0 / 31.0).abs() < 1e-9));
        // One very chatty try among six moves the sum a long way and is still one task of six.
        assert_eq!(clearly_more(&pairs(&[(30, 5), (5, 5), (5, 5), (5, 5), (5, 5), (5, 5)]), 1.5, 8.0), None);
        // Twice as much, but of very little: under the floor.
        assert_eq!(clearly_more(&pairs(&[(2, 1), (2, 1), (2, 1), (2, 1)]), 1.5, 8.0), None);
        // Too few to say, or nothing measured on the running build (a stand-in AI reports no tokens).
        assert_eq!(clearly_more(&pairs(&[(10, 5), (8, 4), (12, 6)]), 1.5, 8.0), None);
        assert_eq!(clearly_more(&pairs(&[(9, 0), (9, 0), (9, 0), (9, 0)]), 1.5, 8.0), None);
        // Cheaper is never a problem.
        assert_eq!(clearly_more(&pairs(&[(5, 10), (4, 8), (6, 12), (5, 10)]), 1.5, 8.0), None);
    }

    #[test]
    fn the_running_build_has_to_do_a_task_twice_in_three_tries_before_the_new_one_is_blamed() {
        let tries = |seq: &[bool]| {
            let mut it = seq.iter().copied();
            let mut n = 0;
            let verdict = old_does_it(|| { n += 1; it.next().unwrap() });
            (verdict, n)
        };
        assert_eq!(tries(&[true, true]), (true, 2));
        assert_eq!(tries(&[true, false, true]), (true, 3));
        assert_eq!(tries(&[false, true, true]), (true, 3));
        assert_eq!(tries(&[false, false]), (false, 2), "two misses settle it");
        assert_eq!(tries(&[true, false, false]), (false, 3), "one lucky try is not enough");
    }

    #[test]
    fn a_try_costs_the_time_the_build_spent_not_the_wait_for_the_ai() {
        let thread = json!({"usage": {"calls": 6, "total_tokens": 9000, "prompt_tokens": 8000, "completion_tokens": 500, "latency_ms": 70_000}});
        assert_eq!(cost_of(&thread, 75_000), Cost { calls: 6, tokens: 9000, ms: 5_000 });
        // No usage at all (a stand-in AI): everything counts as the build's own time.
        assert_eq!(cost_of(&json!({}), 1_200), Cost { calls: 0, tokens: 0, ms: 1_200 });
        // Calls that overlap can add up to more than the turn took.
        assert_eq!(cost_of(&json!({"usage": {"latency_ms": 9_000}}), 4_000).ms, 0);
    }

    #[test]
    fn cases_are_the_newest_finished_requests_once_each() {
        let dir = std::env::temp_dir().join(format!("replay-cases-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let work = |ts: u64, task: &str, finished: bool| json!({"ts": ts, "task": task, "summary": "done 100", "files": ["a.md"], "finished": finished, "thread_id": "t"});
        for (p, entries) in [("ada", vec![work(1, "Old one", true), work(5, "Quote Acme", true), work(2, "Unfinished", false)]), ("bob", vec![work(9, "quote acme", true), work(7, "Pasted", true), work(3, &"x".repeat(2000), true)])] {
            std::fs::create_dir_all(dir.join("people").join(p)).unwrap();
            std::fs::write(dir.join("people").join(p).join("work.json"), json!({"entries": entries}).to_string()).unwrap();
        }
        let got = pick_cases(&dir, 3);
        assert_eq!(got.iter().map(|c| (c.person.as_str(), c.task.as_str())).collect::<Vec<_>>(), vec![("bob", "quote acme"), ("bob", "Pasted"), ("ada", "Old one")]);
        assert_eq!(pick_cases(&dir, 1).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
