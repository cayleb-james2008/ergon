//! Recurring work runs on one engine: routines. The company's own standing jobs (the office duties, the
//! weekly access review) are routines in `company/routines.json`; the stored ones move over without moving
//! in time, and the agent and the lists see them like any other. Every clock here is mocked: no test waits.

use ergon_rs::company_routines as cr;
use ergon_rs::{routines, scheduler, Config, ToolCtx};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex, RwLock};

const HOUR: u64 = 3_600_000;
const DAY: u64 = 24 * HOUR;
/// Monday 7 December 2026, 08:30 UTC; the Friday before it and the Saturday between are 3 and 2 days earlier.
const MON_0830: u64 = 1_796_632_200_000;

fn cfg(tag: &str) -> Config {
    let root = std::env::temp_dir().join(format!("ergon-one-engine-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None };
    cfg.ensure_dirs().unwrap();
    cfg
}

fn company(cfg: &Config) -> Vec<Value> {
    routines::list_routines(&cr::dir(&cfg.data_dir))
}

fn job(cfg: &Config, template: &str) -> Value {
    routines::get_routine(&cr::dir(&cfg.data_dir), &cr::id(template)).unwrap()
}

#[test]
fn a_weekdays_routine_fires_monday_to_friday_and_not_on_the_weekend() {
    // "weekdays 08:30" is what the agent, the Weekdays button and a converted delegation item all save.
    // It used to be stored and then never run, because the scheduler did not know the word.
    let dir = cfg("weekdays").data_dir;
    let r = routines::create_routine(&dir, "Stock count", "Count the stock", "weekdays 08:30", None).unwrap();
    assert_eq!(scheduler::enrich_routine_json(&r, MON_0830, &[])["cadence_label"], "weekdays 08:30");
    let ran_friday = |r: &Value, at: u64| {
        let mut r = r.clone();
        r["last_run_ms"] = json!(at);
        r
    };
    let fri = MON_0830 - 3 * DAY;
    let after_fri = ran_friday(&r, fri);
    assert!(!scheduler::is_routine_due(&after_fri, fri + DAY), "Saturday 08:30 is not a work day");
    assert!(!scheduler::is_routine_due(&after_fri, fri + 2 * DAY + HOUR), "nor is Sunday");
    assert!(!scheduler::is_routine_due(&after_fri, MON_0830 - 1), "one second before Monday 08:30");
    assert!(scheduler::is_routine_due(&after_fri, MON_0830), "Monday 08:30");
    let after_mon = ran_friday(&r, MON_0830);
    assert!(!scheduler::is_routine_due(&after_mon, MON_0830 + DAY - 1) && scheduler::is_routine_due(&after_mon, MON_0830 + DAY));
}

#[test]
fn a_weekdays_routine_saved_before_this_fix_starts_running_without_being_touched() {
    let dir = cfg("stored").data_dir;
    // The record as it sits on a box today: a schedule word the old scheduler could not read.
    let old = json!({"id": "rtn-1", "name": "Send the report", "prompt": "Send the report", "schedule": "weekdays 08:30", "enabled": true,
        "created_ms": MON_0830 - 10 * DAY, "last_run_ms": null, "run_count": 0});
    std::fs::write(routines::routines_path(&dir), json!({"routines": [old]}).to_string()).unwrap();
    let list = routines::list_routines(&dir);
    assert_eq!(scheduler::find_due_routines(&list, MON_0830).len(), 1);
    assert_eq!(scheduler::find_due_routines(&list, MON_0830 - 2 * DAY).len(), 1, "never run, so due at the first weekday slot since it was made");
}

#[test]
fn the_company_jobs_move_over_keeping_their_place_in_time_and_are_not_made_twice() {
    let c = cfg("seed");
    let now = MON_0830 + 40 * DAY;
    // The old clocks last ran an hour and four days ago.
    let (office, access) = (now - HOUR / 2, now - 4 * DAY);
    std::fs::create_dir_all(cr::dir(&c.data_dir)).unwrap();
    std::fs::write(cr::dir(&c.data_dir).join("duties.json"), json!({"last_check_ms": office}).to_string()).unwrap();
    std::fs::write(cr::dir(&c.data_dir).join("it_duties.json"), json!({"duties": {"access_review": {"last_run_ms": access}}}).to_string()).unwrap();
    cr::seed(&c, now);
    cr::seed(&c, now + HOUR);
    let all = company(&c);
    assert_eq!(all.len(), 4, "once each: {all:?}");
    for t in ["follow-ups", "brief", "meeting-prep"] {
        let r = job(&c, t);
        assert_eq!(r["template"], t);
        assert_eq!(r["last_run_ms"], office, "{t} carries over when the old clock last ran it");
        assert!(!scheduler::is_routine_due(&r, office + HOUR - 1) && scheduler::is_routine_due(&r, office + HOUR), "{t} is next due an hour after that");
    }
    let r = job(&c, "access-review");
    assert!(!scheduler::is_routine_due(&r, access + 7 * DAY - 1) && scheduler::is_routine_due(&r, access + 7 * DAY), "the review stays weekly from its last run");
    // Pausing one survives the next start.
    routines::patch_routine(&cr::dir(&c.data_dir), &cr::id("brief"), &json!({"enabled": false})).unwrap();
    cr::seed(&c, now + 2 * HOUR);
    assert_eq!(job(&c, "brief")["enabled"], false);
    assert!(cr::paused(&c.data_dir, "brief") && !cr::paused(&c.data_dir, "meeting-prep"));
}

#[test]
fn a_job_that_never_ran_is_due_at_once_as_it_was_before() {
    let c = cfg("fresh");
    let now = MON_0830;
    cr::seed(&c, now);
    for r in company(&c) {
        assert!(scheduler::is_routine_due(&r, now), "{} should be due on the first tick", r["name"]);
    }
}

#[test]
fn due_jobs_run_once_on_the_engine_and_leave_the_same_history_as_any_routine() {
    let c = cfg("run");
    let people = RwLock::new(ergon_rs::PeopleState::load(&c));
    let auth = ergon_rs::auth::AuthStore::load(&c.data_dir);
    let now = MON_0830;
    cr::seed(&c, now);
    let mut pings = 0;
    let mut go = |at: u64| cr::run_due(&c, &auth, &people, at, |_, _, _, _| pings += 1);
    let first = go(now);
    assert_eq!(first.len(), 4, "all four were due: {first:?}");
    assert!(go(now + HOUR / 2).is_empty(), "half an hour on, nothing is due");
    let hourly = go(now + HOUR);
    assert_eq!(hourly.len(), 3, "an hour on, the three hourly ones: {hourly:?}");
    assert!(!hourly.contains(&cr::id("access-review")));
    assert_eq!(go(now + 7 * DAY).len(), 4, "a week on, all four again");
    let history = scheduler::list_run_history(&cr::dir(&c.data_dir), Some(&cr::id("access-review")), 10);
    assert_eq!(history.len(), 2, "{history:?}");
    assert!(history.iter().all(|h| h.status == "ok" && h.trigger == "scheduled"));
    assert_eq!(job(&c, "access-review")["run_count"], 2);
    assert_eq!(job(&c, "access-review")["last_run_ms"], now + 7 * DAY);
    // A paused job stays quiet however long it waits.
    routines::patch_routine(&cr::dir(&c.data_dir), &cr::id("meeting-prep"), &json!({"enabled": false})).unwrap();
    let later = go(now + 30 * DAY);
    assert_eq!(later.len(), 3, "{later:?}");
    assert!(!later.contains(&cr::id("meeting-prep")));
}

fn tools(c: &Config) -> (ToolCtx, Config) {
    let ctx = ToolCtx { library: Arc::new(Mutex::new(ergon_rs::library::Library::load(&c.data_dir))), root_data_dir: c.data_dir.clone(), person_id: "me".into() };
    (ctx, c.clone())
}

fn say(c: &Config, args: Value) -> String {
    let (ctx, cfg) = tools(c);
    ergon_rs::tools::execute_tool_full(&cfg, &ctx, "schedule_task", &args).unwrap()
}

#[test]
fn the_agent_pauses_retimes_and_lists_company_jobs_in_the_words_it_uses_for_any_routine() {
    let c = cfg("agent");
    cr::seed(&c, MON_0830);
    // Stopping the morning brief pauses its routine, makes no new one, and says how to bring it back.
    let out = say(&c, json!({"task": "morning brief", "when": "off"}));
    assert!(out.starts_with("Paused"), "{out}");
    assert_eq!(job(&c, "brief")["enabled"], false);
    assert!(routines::list_routines(&c.data_dir).is_empty());
    // Asking again with a time brings it back at that time.
    let out = say(&c, json!({"task": "morning brief", "when": "weekdays 07:00"}));
    assert!(out.starts_with("Changed"), "{out}");
    assert_eq!(job(&c, "brief")["enabled"], true);
    assert_eq!(scheduler::enrich_routine_json(&job(&c, "brief"), MON_0830, &[])["cadence_label"], "weekdays 07:00");
    // The review moves to Friday.
    say(&c, json!({"task": "weekly access review", "when": "weekly fri 09:00"}));
    assert_eq!(job(&c, "access-review")["schedule"], "weekly fri");
    // A task of your own that only mentions the brief is its own routine and leaves the company's alone.
    let own = say(&c, json!({"task": "Every morning send me the brief on new leads", "when": "daily 07:30"}));
    assert!(own.starts_with("Scheduled"), "{own}");
    assert_eq!(routines::list_routines(&c.data_dir).len(), 1);
    assert_eq!(job(&c, "brief")["enabled"], true);
    let listed = say(&c, json!({"when": "list"}));
    assert!(listed.contains("Morning brief") && listed.contains("Every morning send me the brief on new leads"), "{listed}");
}

#[test]
fn naming_the_standing_job_in_replaces_moves_that_job_however_the_task_is_worded() {
    let c = cfg("replaces");
    cr::seed(&c, MON_0830);
    // One of the person's own tasks sounds a lot like the review: it must not take the change.
    say(&c, json!({"task": "Review weekly access logs for the shop", "when": "daily 07:00"}));
    let out = say(&c, json!({"task": "Run the weekly access review every Friday at 9", "when": "weekly fri 09:00", "replaces": "weekly access review"}));
    assert!(out.starts_with("Changed") && out.contains("Weekly access review"), "{out}");
    assert_eq!(job(&c, "access-review")["schedule"], "weekly fri");
    assert_eq!(job(&c, "access-review")["enabled"], true);
    let mine = routines::list_routines(&c.data_dir);
    assert_eq!((mine.len(), mine[0]["schedule"].as_str()), (1, Some("daily 07:00")), "{mine:?}");
    // A shorter way of naming it works too, and a paused job comes back with the new time.
    say(&c, json!({"task": "stop the weekly access review", "when": "off", "replaces": "weekly access review"}));
    assert_eq!(job(&c, "access-review")["enabled"], false);
    say(&c, json!({"task": "go through the weekly company access review", "when": "weekly mon 08:00", "replaces": "the access review"}));
    assert_eq!((job(&c, "access-review")["schedule"].as_str(), job(&c, "access-review")["enabled"].as_bool()), (Some("weekly mon 08:00"), Some(true)));
    assert_eq!(routines::list_routines(&c.data_dir).len(), 1, "their own task stayed");
}

#[test]
fn stopping_a_task_stops_the_one_that_fits_best_and_asks_when_two_fit_equally() {
    let c = cfg("stop-best");
    cr::seed(&c, MON_0830);
    say(&c, json!({"task": "Send the weekly delivery summary to the crew", "when": "weekly fri 15:00"}));
    say(&c, json!({"task": "Reminder for Pat about delivery summary figures", "when": "weekly mon 08:00"}));
    say(&c, json!({"task": "Count the stock in the company db", "when": "weekly wed 12:00"}));
    // Two equal fits: nothing is stopped and both are named.
    let out = say(&c, json!({"task": "delivery summary", "when": "off"}));
    assert!(out.starts_with("More than one") && out.contains("crew") && out.contains("Pat"), "{out}");
    assert_eq!(routines::list_routines(&c.data_dir).len(), 3);
    // One clearly better fit: only that one goes.
    let out = say(&c, json!({"task": "delivery summary reminder", "when": "off"}));
    assert!(out.starts_with("Stopped: 1"), "{out}");
    let left: Vec<String> = routines::list_routines(&c.data_dir).iter().map(|r| r["prompt"].as_str().unwrap_or("").to_string()).collect();
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left.iter().any(|p| p.contains("crew")) && left.iter().any(|p| p.contains("stock")), "{left:?}");
}

fn growth(c: &Config, args: Value) -> Value {
    let (ctx, cfg) = tools(c);
    serde_json::from_str(&ergon_rs::tools::execute_tool_full(&cfg, &ctx, "growth_loop", &args).unwrap()).unwrap()
}

#[test]
fn a_priority_that_iterates_gets_its_check_as_a_routine_and_pausing_it_pauses_the_check() {
    let c = cfg("growth");
    let id = |r: &Value| r["bottleneck"]["id"].as_str().unwrap().to_string();
    // Not asked to iterate: nothing is scheduled, so a request to "check weekly" is one schedule_task and nothing more.
    growth(&c, json!({"action": "create_bottleneck", "title": "Quote reply time", "north_star_metric": "hours to reply", "unit": "h", "baseline_value": 30.0, "target_value": 4.0}));
    assert!(routines::list_routines(&c.data_dir).is_empty());
    // Set to iterate: one routine, weekly, in the saver's own list.
    let b = growth(&c, json!({"action": "create_bottleneck", "title": "Estimate follow-up rate", "north_star_metric": "% followed up", "unit": "%", "baseline_value": 40.0, "target_value": 90.0, "auto_iterate": true}));
    let mine = routines::list_routines(&c.data_dir);
    assert_eq!(mine.len(), 1, "{mine:?}");
    assert_eq!(mine[0]["id"], format!("tpl-growth-{}", id(&b)));
    assert_eq!(mine[0]["template"], "growth");
    assert!(mine[0]["prompt"].as_str().unwrap().contains("Estimate follow-up rate"));
    assert_eq!(scheduler::enrich_routine_json(&mine[0], MON_0830, &[])["cadence_label"], "weekly mon");
    // Saving it again does not add a second, and a pause on the priority pauses the check.
    growth(&c, json!({"action": "create_bottleneck", "id": id(&b), "title": "Estimate follow-up rate", "north_star_metric": "% followed up", "unit": "%", "baseline_value": 40.0, "target_value": 90.0, "auto_iterate": true, "status": "paused"}));
    let mine = routines::list_routines(&c.data_dir);
    assert_eq!((mine.len(), mine[0]["enabled"].clone()), (1, json!(false)));
    // Asking the agent to stop the check pauses it rather than deleting it, so it is not made again behind your back.
    growth(&c, json!({"action": "create_bottleneck", "id": id(&b), "title": "Estimate follow-up rate", "north_star_metric": "% followed up", "unit": "%", "baseline_value": 40.0, "target_value": 90.0, "auto_iterate": true}));
    assert_eq!(routines::list_routines(&c.data_dir)[0]["enabled"], true);
    let out = say(&c, json!({"task": "Check on the estimate follow-up rate priority", "when": "off"}));
    assert!(out.starts_with("Stopped"), "{out}");
    let mine = routines::list_routines(&c.data_dir);
    assert_eq!((mine.len(), mine[0]["enabled"].clone()), (1, json!(false)));
}

fn http(port: u16, method: &str, path: &str, body: Option<&Value>, cookie: &str) -> (u16, Value, String) {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
    let body = body.map(|b| b.to_string());
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nCookie: {cookie}\r\n");
    if let Some(b) = &body {
        req.push_str(&format!("Content-Type: application/json\r\nContent-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).unwrap();
    if let Some(b) = &body {
        s.write_all(b.as_bytes()).unwrap();
    }
    let mut raw = String::new();
    let _ = s.read_to_string(&mut raw);
    let (head, rest) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let set = head.lines().filter(|l| l.to_ascii_lowercase().starts_with("set-cookie:")).filter_map(|l| l.split_once(':').and_then(|(_, v)| v.split(';').next()).map(|c| c.trim().to_string())).find(|c| c.starts_with("ergon_session=")).unwrap_or_default();
    (status, serde_json::from_str(rest).unwrap_or(Value::Null), set)
}

#[test]
fn on_a_real_server_the_scheduler_runs_the_company_jobs_and_only_the_company_sees_them() {
    std::env::set_var("ERGON_SCHEDULER_TICK_MS", "250");
    let c = cfg("server");
    let policy = ergon_rs::tripwire::ScopedLocalPolicy::new(&c.data_dir, Some(true), Some(false));
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let cc = c.clone();
    std::thread::spawn(move || { let _ = ergon_rs::serve_with_gate(l, cc, None); });
    std::thread::sleep(std::time::Duration::from_millis(100));
    let (st, v, admin) = http(port, "POST", "/api/auth/setup", Some(&json!({"username": "admin", "password": "AdminPassword123", "display_name": "Ada Admin", "email": "ada@demo.example"})), "");
    assert_eq!(st, 201, "{v}");
    let (st, v, _) = http(port, "POST", "/api/auth/users", Some(&json!({"username": "sam", "password": "Passw0rd-long-1", "role": "member", "display_name": "Sam Member", "email": "sam@demo.example"})), &admin);
    assert_eq!(st, 201, "{v}");
    let (_, _, sam) = http(port, "POST", "/api/auth/login", Some(&json!({"username": "sam", "password": "Passw0rd-long-1"})), "");

    // Never run before, so every job is due at the first tick; the scheduler itself runs them.
    let mut ran = false;
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        let (_, v, _) = http(port, "GET", "/api/routines", None, &admin);
        ran = v["routines"].as_array().unwrap().iter().filter(|r| r["company"] == true).all(|r| r["run_count"].as_u64().unwrap_or(0) >= 1);
        if ran && v["routines"].as_array().unwrap().len() == 4 { break; }
    }
    let (_, v, _) = http(port, "GET", "/api/routines", None, &admin);
    let mine = v["routines"].as_array().unwrap();
    assert!(ran && mine.len() == 4, "the scheduler did not run the company jobs: {v}");
    assert!(mine.iter().all(|r| r["template"].is_string() && r["last_status"] == "ok"));
    assert!(mine.iter().any(|r| r["id"] == "tpl-brief" && r["cadence_label"] == "every 1h"));
    // The chat's tray asks for the brief list: the same jobs, without the receipt check.
    let (_, brief, _) = http(port, "GET", "/api/routines?brief=1", None, &admin);
    let ids = |v: &Value| v["routines"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    assert_eq!(ids(&brief), ids(&v), "{brief}");

    // A member sees none of them and cannot touch one; the admin pauses one with the same call as any routine.
    assert_eq!(http(port, "GET", "/api/routines", None, &sam).1["routines"].as_array().unwrap().len(), 0);
    assert_eq!(http(port, "PATCH", "/api/routines/tpl-brief", Some(&json!({"enabled": false})), &sam).0, 404);
    let (st, v, _) = http(port, "PATCH", "/api/routines/tpl-brief", Some(&json!({"enabled": false})), &admin);
    assert_eq!((st, v["routine"]["enabled"].clone(), v["routine"]["company"].clone()), (200, json!(false), json!(true)), "{v}");
    let (_, v, _) = http(port, "GET", "/api/routines", None, &admin);
    assert_eq!(v["routines"].as_array().unwrap().iter().find(|r| r["id"] == "tpl-brief").unwrap()["enabled"], false);
    drop(policy);
}

#[test]
fn box_health_says_so_when_the_weekly_access_review_is_paused() {
    let c = cfg("coverage");
    cr::seed(&c, MON_0830);
    let before = ergon_rs::it_duties::coverage(&c.data_dir, MON_0830)[0].2.clone();
    assert!(!before.contains("paused"), "{before}");
    routines::patch_routine(&cr::dir(&c.data_dir), &cr::id("access-review"), &json!({"enabled": false})).unwrap();
    let after = ergon_rs::it_duties::coverage(&c.data_dir, MON_0830)[0].2.clone();
    assert!(after.contains("The weekly access review is paused"), "{after}");
}
