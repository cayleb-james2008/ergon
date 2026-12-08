//! A website change measured on real numbers. A real server, a real git folder with a real bare repository as its
//! origin, a real daily visit table on disk; the only stand-ins are at the outside edge: the deploy service that
//! records its calls and the days themselves (the check is told what day it is). Nothing goes live before a yes,
//! a clearly worse change is put back by itself, a clearly better one waits for a yes before it is shared.

use ergon_rs::{execute_tool_full, growth_engine, library::Library, proactive_offers, records, serve, site, Config, Person, ToolCtx};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const DAY: u64 = 86_400_000;
const PAGES: [&str; 3] = ["/", "/services", "/contact"];
const COLS: [&str; 3] = ["Visits", "Form submits", "Call clicks"];

fn call(addr: SocketAddr, method: &str, path: &str, body: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (head.split_whitespace().nth(1).unwrap().parse().unwrap(), serde_json::from_str(body).unwrap_or(Value::Null))
}

/// A deploy service that answers 200 and counts the calls.
fn fake_deploy() -> (SocketAddr, Arc<Mutex<usize>>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let hits = Arc::new(Mutex::new(0usize));
    let h = hits.clone();
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    len = v.trim().parse().unwrap_or(0);
                }
            }
            let _ = r.read_exact(&mut vec![0u8; len]);
            *h.lock().unwrap() += 1;
            let out = r#"{"message":"queued"}"#;
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    (addr, hits)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).to_string()
}

/// The company's own numbers for one day: a steady level with a few percent of ordinary swing.
fn level(page: &str, col: &str, k: i64) -> f64 {
    let base = match (page, col) {
        ("/", "Visits") => 600.0,
        ("/services", "Visits") => 400.0,
        ("/contact", "Visits") => 500.0,
        ("/contact", "Form submits") => 60.0,
        ("/", "Call clicks") => 20.0,
        ("/contact", "Call clicks") => 40.0,
        _ => 0.0,
    };
    let p = PAGES.iter().position(|x| *x == page).unwrap() as i64;
    let c = COLS.iter().position(|x| *x == col).unwrap() as i64;
    let swing = (((k * 31 + p * 17 + c * 7).rem_euclid(9)) as f64 - 4.0) / 50.0; // within 8%
    base * (1.0 + swing)
}

struct Env {
    root: PathBuf,
    c: Config,
    pc: Config,
    ctx: ToolCtx,
    addr: SocketAddr,
    origin: PathBuf,
    site: PathBuf,
    deploy: String,
    hits: Arc<Mutex<usize>>,
    now: u64,
}

/// A company box with a site and 14 days before and 14 days after today in its visit table. `after` says what
/// happens to a page's number once the change is live: (page, column) -> share of its usual level.
fn env(name: &str, after: impl Fn(&str, &str) -> f64) -> Env {
    std::env::set_var("ERGON_MODE", "manager");
    std::env::set_var("ERGON_ALLOW_LOCAL_CONNECTORS", "1");
    let root = std::env::temp_dir().join(format!("ergon-sitetests-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: "http://127.0.0.1:9".into(), model_id: "offline".into(), api_key: None };
    c.ensure_dirs().unwrap();
    let pc = c.person_config(&Person { id: "default".into(), name: "You".into(), role: String::new() });
    pc.ensure_dirs().unwrap();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    let cc = c.clone();
    std::thread::spawn(move || {
        let _ = serve(l, cc);
    });
    std::thread::sleep(Duration::from_millis(80));
    let ctx = ToolCtx { library: Arc::new(Mutex::new(Library::load(&c.data_dir))), root_data_dir: c.data_dir.clone(), person_id: "default".into() };

    let (dep, hits) = fake_deploy();
    let body = json!({"name": "Deploy site", "kind": "rest_api", "method": "POST", "url": format!("http://127.0.0.1:{}/deploy", dep.port()), "require_approval": true});
    assert_eq!(call(addr, "POST", "/api/connectors/outbound", &body.to_string()).0, 201);
    let (_, list) = call(addr, "GET", "/api/connectors", "");
    let deploy = list["outbound"].as_array().or(list["connectors"].as_array()).unwrap().iter().find(|x| x["name"] == "Deploy site").unwrap()["id"].as_str().unwrap().to_string();

    let origin = root.join("site.git");
    git(&root, &["init", "--bare", "-b", "main", origin.to_str().unwrap()]);
    let site = pc.workspace_dir.join("website");
    git(&root, &["clone", origin.to_str().unwrap(), site.to_str().unwrap()]);
    git(&site, &["checkout", "-b", "main"]);
    std::fs::write(site.join("contact.html"), "<h1>Contact us</h1>").unwrap();
    git(&site, &["add", "-A"]);
    git(&site, &["commit", "-m", "start"]);
    git(&site, &["push", "origin", "main"]);

    // 14 days before today, today, and 14 days after: one row per page per day.
    let now = records::now_millis();
    let mut csv = String::from("Date,Page,Visits,Form submits,Call clicks\n");
    for k in -14i64..=14 {
        let date = records::date_string((now as i64 + k * DAY as i64) as u64);
        for page in PAGES {
            let v: Vec<String> = COLS.iter().map(|col| format!("{}", (level(page, col, k) * if k > 0 { after(page, col) } else { 1.0 }).round())).collect();
            csv.push_str(&format!("{date},{page},{}\n", v.join(",")));
        }
    }
    std::fs::create_dir_all(pc.workspace_dir.join("analytics")).unwrap();
    std::fs::write(pc.workspace_dir.join("analytics/visits.csv"), csv).unwrap();
    Env { root, c, pc, ctx, addr, origin, site, deploy, hits, now }
}

fn watch() -> Value {
    json!({"path": "analytics/visits.csv", "date": "Date", "page": "Page", "pages": ["/contact"], "visits": "Visits", "target": "Form submits", "also": ["Call clicks"], "days": 14, "idea": "A shorter form and a phone button at the top"})
}

impl Env {
    fn publish(&self, w: Value) -> Result<String, String> {
        execute_tool_full(&self.pc, &self.ctx, "publish_website", &json!({"deploy_connector": self.deploy, "watch": w}))
    }
    fn pending(&self, kind: &str) -> Vec<Value> {
        let (_, brief) = call(self.addr, "GET", "/api/brief", "");
        brief["pending_decisions"].as_array().cloned().unwrap_or_default().into_iter().filter(|d| d["kind"] == kind).collect()
    }
    fn say(&self, id: &str, answer: &str) -> u16 {
        call(self.addr, "POST", &format!("/api/decisions/{id}/{answer}"), "").0
    }
    fn origin_log(&self) -> Vec<String> {
        git(&self.origin, &["log", "--format=%s", "main"]).lines().map(str::to_string).collect()
    }
    /// Edit the contact page, ask, and say yes. The test is now running.
    fn ship(&self) {
        std::fs::write(self.site.join("contact.html"), "<h1>Contact us: call or write</h1>").unwrap();
        self.publish(watch()).unwrap();
        let id = self.pending("site_publish")[0]["id"].as_str().unwrap().to_string();
        assert_eq!(self.say(&id, "approve"), 200);
    }
    fn experiment(&self) -> growth_engine::GrowthExperiment {
        growth_engine::load_experiments(&self.c.data_dir).into_iter().next().expect("a test was opened")
    }
    fn notices(&self) -> Vec<proactive_offers::NotificationItem> {
        proactive_offers::load_notifications(&self.pc.data_dir).into_iter().filter(|n| n.kind == "site_test").collect()
    }
    fn later(&self, days: u64) -> usize {
        site::check_due(&self.c, self.now + days * DAY)
    }
    fn done(self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn a_clearly_better_change_stays_and_is_offered_for_the_playbook() {
    let e = env("win", |p, c| if p == "/contact" && c == "Form submits" { 1.5 } else { 1.0 });
    std::fs::write(e.site.join("contact.html"), "<h1>Contact us: call or write</h1>").unwrap();
    // The card says what will be watched and what happens; nothing is live and nothing is open yet.
    let said = e.publish(watch()).unwrap();
    assert!(said.contains("measured for 14 days"), "{said}");
    let card = e.pending("site_publish");
    let steps = card[0]["steps"].to_string();
    assert!(steps.contains("Watching Form submits on /contact for 14 days") && steps.contains("clearly worse"), "{steps}");
    assert_eq!(card[0]["summary"], "Put 1 changed page on the live website and watch the numbers for 14 days?");
    let before: f64 = steps.split("Before the change: ").nth(1).unwrap().split(' ').next().unwrap().parse().unwrap();
    assert!((55.0..65.0).contains(&before), "{steps}");
    assert_eq!(e.origin_log(), ["start"]);
    assert_eq!(*e.hits.lock().unwrap(), 0);
    assert!(growth_engine::load_experiments(&e.c.data_dir).is_empty());
    // A yes publishes, deploys once and starts the clock.
    let id = card[0]["id"].as_str().unwrap().to_string();
    assert_eq!(e.say(&id, "approve"), 200);
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    assert_eq!(*e.hits.lock().unwrap(), 1);
    assert_eq!(e.experiment().verdict, "running");
    // Ten days in is too soon to say.
    assert_eq!(e.later(10), 0);
    assert_eq!(e.experiment().verdict, "running");
    // The days are up: form submits rose clearly, nothing else moved, the page stays and a card asks about sharing.
    assert_eq!(e.later(16), 1);
    let x = e.experiment();
    assert_eq!(x.verdict, "proposed");
    assert!(x.lift_pct.unwrap() > 40.0 && x.lift_pct.unwrap() < 60.0, "{:?}", x.lift_pct);
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    assert_eq!(*e.hits.lock().unwrap(), 1);
    let card = e.pending("growth_winner");
    assert_eq!(card.len(), 1, "one card to share the win");
    assert!(card[0]["summary"].as_str().unwrap().contains("Form submits: 59.9 a day before, 89.8 now at the same site traffic (+50%)"), "{}", card[0]["summary"]);
    assert!(growth_engine::load_experiments(&e.c.data_dir).iter().all(|x| x.promoted_breakthrough_id.is_none()), "nothing is shared before the yes");
    let notice = e.notices();
    assert_eq!(notice.len(), 1);
    assert_eq!(notice[0].title, "Your website change worked");
    // Judging again does nothing; a yes shares it.
    assert_eq!(e.later(17), 0);
    assert_eq!(e.say(card[0]["id"].as_str().unwrap(), "approve"), 200);
    assert_eq!(e.experiment().verdict, "winner");
    assert!(e.experiment().promoted_breakthrough_id.is_some());
    e.done();
}

#[test]
fn a_clearly_worse_change_is_put_back_by_itself() {
    let e = env("loss", |p, c| if p == "/contact" && c == "Form submits" { 0.5 } else { 1.0 });
    e.ship();
    assert_eq!(e.later(16), 1);
    let x = e.experiment();
    assert_eq!(x.verdict, "reverted");
    assert!(x.lift_pct.unwrap() < -40.0, "{:?}", x.lift_pct);
    // A new commit undoes it: the repository has the old page again, and the deploy ran a second time.
    assert_eq!(e.origin_log()[0], "Website change put back by Ergon: the numbers were clearly worse");
    assert_eq!(git(&e.origin, &["show", "main:contact.html"]), "<h1>Contact us</h1>");
    assert_eq!(*e.hits.lock().unwrap(), 2);
    assert_eq!(std::fs::read_to_string(e.site.join("contact.html")).unwrap(), "<h1>Contact us</h1>");
    assert!(e.pending("growth_winner").is_empty());
    let notice = e.notices();
    assert_eq!(notice.len(), 1);
    assert_eq!(notice[0].title, "Put the old page back");
    assert!(notice[0].body.contains("Form submits:") && notice[0].body.contains("(-"), "{}", notice[0].body);
    assert_eq!(e.later(17), 0, "closed tests are not judged again");
    e.done();
}

#[test]
fn a_slow_week_across_the_whole_site_is_not_blamed_on_the_page() {
    // Every page loses 40% of its numbers, the contact page's included: the page did no worse than the rest.
    let e = env("season", |_, _| 0.6);
    e.ship();
    assert_eq!(e.later(16), 1);
    assert_eq!(e.experiment().verdict, "draft");
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon", "the page stays");
    assert_eq!(*e.hits.lock().unwrap(), 1);
    assert!(e.pending("growth_winner").is_empty());
    assert_eq!(e.notices()[0].title, "Website change: no clear difference");
    e.done();
}

#[test]
fn ordinary_swing_is_not_a_result() {
    let e = env("flat", |_, _| 1.0);
    e.ship();
    assert_eq!(e.later(16), 1);
    assert_eq!(e.experiment().verdict, "draft");
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    assert_eq!(e.notices()[0].title, "Website change: no clear difference");
    e.done();
}

#[test]
fn a_better_target_that_costs_visits_is_kept_and_said_so() {
    let e = env("mixed", |p, c| match (p, c) {
        ("/contact", "Form submits") => 1.5,
        ("/contact", "Visits") => 0.7,
        _ => 1.0,
    });
    e.ship();
    assert_eq!(e.later(16), 1);
    assert_eq!(e.notices()[0].title, "Website change: mixed result, kept");
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    e.done();
}

#[test]
fn the_old_page_waits_while_edits_sit_in_the_folder_then_goes_back() {
    let e = env("blocked", |p, c| if p == "/contact" && c == "Form submits" { 0.5 } else { 1.0 });
    e.ship();
    std::fs::write(e.site.join("services.html"), "<h1>Next idea, not published</h1>").unwrap();
    assert_eq!(e.later(16), 0, "not closed: the folder holds edits nobody has published");
    assert_eq!(e.later(17), 0);
    assert_eq!(e.notices().len(), 1, "told once, not every hour");
    assert_eq!(e.experiment().verdict, "running");
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    std::fs::remove_file(e.site.join("services.html")).unwrap();
    assert_eq!(e.later(18), 1);
    assert_eq!(e.experiment().verdict, "reverted");
    assert_eq!(e.origin_log()[0], "Website change put back by Ergon: the numbers were clearly worse");
    assert_eq!(e.notices().len(), 2);
    e.done();
}

#[test]
fn a_change_made_on_top_cannot_go_back_by_itself_and_says_so() {
    let e = env("conflict", |p, c| if p == "/contact" && c == "Form submits" { 0.5 } else { 1.0 });
    e.ship();
    // Someone published a different edit to the same line afterwards.
    std::fs::write(e.site.join("contact.html"), "<h1>Contact: new look</h1>").unwrap();
    git(&e.site, &["commit", "-am", "later edit"]);
    git(&e.site, &["push", "origin", "main"]);
    assert_eq!(e.later(16), 1);
    assert_eq!(e.experiment().verdict, "draft");
    assert_eq!(e.origin_log()[0], "later edit", "nothing was forced");
    assert_eq!(git(&e.site, &["status", "--porcelain"]), "", "the folder is left clean");
    assert_eq!(e.notices()[0].title, "The old page needs a person to put it back");
    e.done();
}

#[test]
fn a_test_that_cannot_be_measured_is_refused_before_the_card_not_two_weeks_later() {
    let e = env("refuse", |_, _| 1.0);
    std::fs::write(e.site.join("contact.html"), "<h1>Changed</h1>").unwrap();
    // A page name the table does not use.
    let mut w = watch();
    w["pages"] = json!(["/kontakt"]);
    let err = e.publish(w).unwrap_err();
    assert!(err.contains("was zero"), "{err}");
    // A column that is not there says which columns are.
    let mut w = watch();
    w["target"] = json!("Signups");
    assert!(e.publish(w).unwrap_err().contains("Columns:"));
    // Nothing the model sends can leave the card half made.
    assert!(e.pending("site_publish").is_empty());
    // Without a watch it is the plain publish, as before.
    e.publish(Value::Null).unwrap();
    assert!(e.pending("site_publish")[0].get("watch").is_none());
    e.done();
}

#[test]
fn one_measured_change_at_a_time() {
    let e = env("one", |_, _| 1.0);
    e.ship();
    std::fs::write(e.site.join("about.html"), "<h1>About</h1>").unwrap();
    let err = e.publish(watch()).unwrap_err();
    assert!(err.contains("still being measured"), "{err}");
    // Publishing without measuring is still allowed.
    assert!(e.publish(Value::Null).is_ok());
    e.done();
}

#[test]
fn numbers_that_never_arrive_let_the_test_go_and_the_page_stays() {
    let e = env("late", |_, _| 1.0);
    e.ship();
    // The analytics export stops at the day of the change.
    let path = e.pc.workspace_dir.join("analytics/visits.csv");
    let today = records::date_string(e.now);
    let kept: Vec<String> = std::fs::read_to_string(&path).unwrap().lines().filter(|l| l.starts_with("Date") || l[..10] <= *today).map(str::to_string).collect();
    std::fs::write(&path, kept.join("\n")).unwrap();
    assert_eq!(e.later(16), 0, "late numbers are waited for");
    assert_eq!(e.experiment().verdict, "running");
    assert_eq!(e.later(31), 1, "then the test is let go");
    assert_eq!(e.experiment().verdict, "draft");
    assert_eq!(e.origin_log()[0], "Website update approved in Ergon");
    assert_eq!(e.notices()[0].title, "Website change: not measured");
    e.done();
}
