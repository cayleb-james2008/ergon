//! The memory keeper: the nightly pass that keeps the company's shared notes true. The ordinary tests use a
//! stand-in model that judges by plain rules and counts its calls; `real_model_*` is ignored by default (it sends
//! 200 made-up notes to the model provider and takes a while): run it on purpose with
//!   ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --release --test memory_keeper real_model -- --ignored --nocapture
//! Demo data only. The key is read from the file, handed to the model client, and never printed or written.

use ergon_rs::auth::{AuthStore, AuthUser, Role};
use ergon_rs::company_db::{self, CompanyMemoryEntry};
use ergon_rs::memory_keeper::{self, Ctx};
use ergon_rs::{records, Config, PeopleState};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

const DAY: u64 = 86_400_000;
/// The keeper runs one pass at a time in a process, so the tests take turns.
static SERIAL: Mutex<()> = Mutex::new(());

fn words(t: &str) -> HashSet<String> {
    t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() > 3).map(str::to_string).collect()
}

fn nums(t: &str) -> Vec<String> {
    t.split(|c: char| !c.is_ascii_digit()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

/// A model that judges by plain rules: the same words and numbers are "same", the same words with other numbers
/// are "conflict", anything else "different"; a note with a number in it "changes". `mode` "garbled" answers in sentences, "lost" says the second look finds
/// something lost or both notes true. Returns its address and
/// how many calls it got.
fn stand_in(mode: &str) -> (String, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let (c, mode) = (calls.clone(), mode.to_string());
    std::thread::spawn(move || {
        for st in l.incoming().flatten() {
            let mut r = BufReader::new(st.try_clone().unwrap());
            let mut len = 0usize;
            loop {
                let mut h = String::new();
                if r.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" { break; }
                if let Some(v) = h.to_lowercase().strip_prefix("content-length:") { len = v.trim().parse().unwrap_or(0); }
            }
            let mut body = vec![0u8; len];
            let _ = r.read_exact(&mut body);
            let sent: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let msgs = sent["messages"].as_array().cloned().unwrap_or_default();
            let (system, user) = (msgs[0]["content"].as_str().unwrap_or("").to_string(), msgs.last().unwrap()["content"].as_str().unwrap_or("").to_string());
            c.fetch_add(1, Ordering::SeqCst);
            let said = if mode == "garbled" {
                "I looked at them and they seem fine!".to_string()
            } else if system.contains("second look") {
                // Answers the second look: nothing is lost and the notes disagree, unless `mode` is "lost".
                let field = if system.contains("\"lost\"") { "lost" } else { "both_true" };
                let pairs: Vec<Value> = user.split("\n\n").enumerate().map(|(i, _)| json!({"n": i + 1, field: mode == "lost"})).collect();
                json!({"pairs": pairs}).to_string()
            } else if system.contains("numbered pair") {
                let pairs: Vec<Value> = user.split("\n\n").enumerate().map(|(i, block)| {
                    let (a, b) = (block.split("\nA: ").nth(1).unwrap_or("").split("\nB: ").next().unwrap_or(""), block.split("\nB: ").nth(1).unwrap_or(""));
                    // Past the "Name, date:" that opens each note.
                    let (a, b) = (a.split_once(": ").map_or(a, |x| x.1), b.split_once(": ").map_or(b, |x| x.1));
                    let (wa, wb) = (words(a), words(b));
                    let close = wa == wb;
                    let verdict = if close && nums(a) == nums(b) { "same" } else if close { "conflict" } else { "different" };
                    json!({"n": i + 1, "verdict": verdict, "about": wa.intersection(&wb).take(3).cloned().collect::<Vec<_>>().join(" "), "best": if a.len() >= b.len() { "A" } else { "B" }})
                }).collect();
                json!({"pairs": pairs}).to_string()
            } else {
                let notes: Vec<Value> = user.lines().enumerate().map(|(i, l)| json!({"n": i + 1, "verdict": if l.split_once(": ").map_or(l, |x| x.1).chars().any(|c| c.is_ascii_digit()) { "changes" } else { "lasting" }})).collect();
                json!({"notes": notes}).to_string()
            };
            let out = json!({"choices": [{"message": {"role": "assistant", "content": said}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string();
            let _ = (&st).write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    (url, calls)
}

struct World {
    cfg: Config,
    auth: AuthStore,
    people: RwLock<PeopleState>,
    users: HashMap<String, AuthUser>,
}

fn world(tag: &str, model: Option<(&str, &str, Option<String>)>, who: &[(&str, &str)]) -> World {
    let root = std::env::temp_dir().join(format!("ergon-keeper-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (url, id, key) = model.map_or(("http://127.0.0.1:9/v1".to_string(), "stub".to_string(), None), |(u, i, k)| (u.to_string(), i.to_string(), k));
    let cfg = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: url, model_id: id, api_key: key };
    cfg.ensure_dirs().unwrap();
    let people = RwLock::new(PeopleState::load(&cfg));
    let auth = AuthStore::load(&cfg.data_dir);
    let mut users = HashMap::new();
    for (name, role) in who {
        let u = auth.create_user(name, "a long enough password 1!", role, Some(name), None, &people, &cfg).unwrap();
        users.insert(name.to_string(), u);
    }
    World { cfg, auth, people, users }
}

impl World {
    fn pid(&self, who: &str) -> String {
        self.users[who].person_id.clone()
    }
    fn ctx(&self) -> Ctx<'_> {
        Ctx { root: &self.cfg, auth: &self.auth, people: &self.people }
    }
    /// A note by `who`, last touched `days` ago.
    fn note(&self, who: &str, scope: &str, text: &str, days: u64) -> String {
        let e = company_db::add_company_memory_from(&self.cfg.data_dir, self.users[who].role, &self.pid(who), "fact", scope, text, "typed").unwrap();
        self.age(&e.id, days);
        e.id
    }
    fn age(&self, id: &str, days: u64) {
        let at = records::now_millis() - days * DAY;
        company_db::edit_all_company_memory(&self.cfg.data_dir, |all| all.iter_mut().filter(|n| n.id == id).for_each(|n| (n.created_ms, n.updated_ms) = (at, at))).unwrap();
    }
    fn notes(&self) -> Vec<CompanyMemoryEntry> {
        company_db::load_company_memory(&self.cfg.data_dir)
    }
    fn has(&self, id: &str) -> bool {
        self.notes().iter().any(|n| n.id == id)
    }
    /// Every waiting question: (person key, decision).
    fn cards(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        for (name, u) in &self.users {
            let p = self.people.read().unwrap().people.iter().find(|p| p.id == u.person_id).cloned().unwrap();
            for d in records::load_decisions(&self.cfg.person_config(&p).data_dir) {
                if d["kind"] == memory_keeper::KIND && d["status"] == "pending" {
                    out.push((name.clone(), d));
                }
            }
        }
        out
    }
    /// Answers one card the way the route does: settle the decision, then let the keeper act on it.
    fn answer(&self, who: &str, card: &Value, yes: bool) -> String {
        let p = self.people.read().unwrap().people.iter().find(|p| p.id == self.users[who].person_id).cloned().unwrap();
        let (decision, _) = records::resolve_decision(&self.cfg.person_config(&p), card["id"].as_str().unwrap(), yes).unwrap();
        memory_keeper::settle(&self.cfg, &decision, yes).unwrap()
    }
    fn night(&self, model: &Config, k: u64, pings: &mut Vec<(String, String)>) -> memory_keeper::Report {
        memory_keeper::run(&self.ctx(), model, records::now_millis() + k * DAY, |pid, title, _| pings.push((pid.to_string(), title.to_string())))
    }
}

const TEAM: &[(&str, &str)] = &[("dana", "admin"), ("ray", "pm"), ("sam", "office"), ("maria", "office"), ("rico", "installer")];

#[test]
fn a_night_finds_a_conflict_a_copy_and_an_old_price_and_asks_the_right_person() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (url, calls) = stand_in("ok");
    let w = world("night", Some((&url, "stub", Some("k".into()))), TEAM);
    let (older, newer) = (w.note("ray", "company", "Steel entry doors take 6 weeks from the signed order.", 250), w.note("sam", "company", "Steel entry doors take 4 weeks from the signed order.", 40));
    let (copy_a, copy_b) = (w.note("sam", "company", "Aluminum bleachers carry a ten year limited warranty on the frame.", 120), w.note("maria", "company", "Aluminum bleachers carry a ten year limited warranty on the frame.", 60));
    let (pm_only, office_only) = (w.note("ray", "role:pm", "The back gate code changes every month; ask the front desk.", 100), w.note("sam", "role:office", "The back gate code changes every month; ask the front desk.", 90));
    let price = w.note("maria", "company", "Dealer price for the 10-row aluminum bleacher is $3,360.", 400);
    let lasting = w.note("ray", "company", "Always save signed quotes in the customer's folder.", 400);
    let import = w.note("dana", "managers", "[import:old-orders] 1,204 rows imported from 'old-orders'. Columns: id, total.", 500);
    let mut pings = Vec::new();
    let rep = w.night(&w.cfg, 0, &mut pings);

    // The copy went, the unsafe pair (different groups) and everything else stayed.
    assert_eq!(rep.merged, 1);
    assert!(w.has(&copy_a) != w.has(&copy_b), "exactly one copy is left");
    let (kept, gone) = if w.has(&copy_a) { (&copy_a, &copy_b) } else { (&copy_b, &copy_a) };
    assert!(w.notes().iter().find(|n| &n.id == kept).unwrap().trail[0].starts_with("Ergon removed a copy"));
    assert!(w.has(&pm_only) && w.has(&office_only), "notes for two different groups cannot stand in for each other");
    assert!(w.has(&import), "the lines imports write for agents are left alone");

    // Two questions: which door note is right (to Sam, who wrote the newer), is the price still right (to Maria).
    let cards = w.cards();
    assert_eq!(cards.len(), 2, "{cards:?}");
    let conflict = cards.iter().find(|(_, d)| d["memory"]["kind"] == "conflict").unwrap();
    assert_eq!(conflict.0, "sam");
    assert!(conflict.1["steps"][0]["text"].as_str().unwrap().starts_with("Newer: sam, "), "{}", conflict.1["steps"]);
    let stale = cards.iter().find(|(_, d)| d["memory"]["kind"] == "stale").unwrap();
    assert_eq!(stale.0, "maria");
    assert_eq!((stale.1["yes"].as_str(), stale.1["no"].as_str()), (Some("Still right"), Some("Out of date")));
    assert!(!cards.iter().any(|(_, d)| d["summary"].as_str().unwrap().contains("signed quotes")), "a lasting note is never asked about");
    assert_eq!(pings.len(), 2);

    // The brain's flags name both notes while the question is open.
    let flags = memory_keeper::flags(&w.cfg.data_dir);
    assert!(flags[&older].contains("newer note") && flags[&newer].contains("older note") && flags[&price].contains("still right"));
    assert!(!flags.contains_key(&lasting));

    // A quiet second night asks the model nothing and raises nothing new.
    let before = calls.load(Ordering::SeqCst);
    let again = w.night(&w.cfg, 1, &mut pings);
    assert_eq!((calls.load(Ordering::SeqCst), again.questions, w.cards().len()), (before, 0, 2));

    // "The newer is right": the older goes (and can be put back), the newer is confirmed.
    let said = w.answer("sam", &conflict.1, true);
    assert!(said.contains("Tidied by Ergon"), "{said}");
    assert!(!w.has(&older) && w.has(&newer));
    assert!(w.notes().iter().find(|n| n.id == newer).unwrap().confirmed_ms > 0);
    assert!(memory_keeper::flags(&w.cfg.data_dir).get(&older).is_none());
    let tidied = memory_keeper::tidied(&w.cfg.data_dir, Role::Pm, &[]);
    assert!(tidied.iter().any(|t| t["id"] == older.as_str() && t["why"] == "older"));
    assert!(tidied.iter().any(|t| t["id"] == gone.as_str() && t["why"] == "copy"));
    // A role that cannot see a note is not shown that it was tidied.
    assert!(memory_keeper::tidied(&w.cfg.data_dir, Role::Installer, &[]).is_empty());
    memory_keeper::restore(&w.cfg.data_dir, Role::Pm, gone).unwrap();
    assert!(w.has(gone));
    assert!(memory_keeper::restore(&w.cfg.data_dir, Role::Installer, &older).is_err());
    let after_restore = w.night(&w.cfg, 2, &mut pings);
    assert_eq!(after_restore.merged, 0, "a copy that was put back is not removed again");
    assert!(w.has(gone));

    // "Still right": the price is confirmed and not asked about for six months.
    w.answer("maria", &stale.1, true);
    assert!(w.notes().iter().find(|n| n.id == price).unwrap().confirmed_ms > 0);
    let later = w.night(&w.cfg, 60, &mut pings);
    assert_eq!(later.questions, 0);
    assert!(w.cards().is_empty());
}

#[test]
fn a_note_changed_after_the_question_is_not_removed_and_each_answer_has_its_effect() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (url, _) = stand_in("ok");
    let w = world("answer", Some((&url, "stub", Some("k".into()))), TEAM);
    let (a, b) = (w.note("ray", "company", "Harbor Supply pays on net 30 terms for every invoice.", 300), w.note("sam", "company", "Harbor Supply pays on net 45 terms for every invoice.", 30));
    let (c, d) = (w.note("ray", "company", "Bench kits need a minimum order of 10 kits at a time.", 200), w.note("sam", "company", "Bench kits need a minimum order of 25 kits at a time.", 20));
    let old = w.note("maria", "company", "Freight fuel surcharge is 12% on outbound loads.", 380);
    let mut pings = Vec::new();
    w.night(&w.cfg, 0, &mut pings);
    let cards = w.cards();
    assert_eq!(cards.len(), 3, "{cards:?}");
    let on = |ids: [&String; 2]| cards.iter().find(|(_, c)| ids.iter().all(|i| c["memory"]["older"]["id"] == i.as_str() || c["memory"]["newer"]["id"] == i.as_str())).unwrap().clone();
    // Someone edits one note while its question waits: the answer must not remove anything.
    company_db::update_company_memory(&w.cfg.data_dir, Role::Office, &b, None, None, Some("Harbor Supply pays on net 60 terms for every invoice.")).unwrap();
    let said = w.answer("sam", &on([&a, &b]).1, true);
    assert!(said.contains("changed after the question"), "{said}");
    assert!(w.has(&a) && w.has(&b));
    // "The older is right": the newer goes.
    w.answer("sam", &on([&c, &d]).1, false);
    assert!(w.has(&c) && !w.has(&d));
    // "Out of date": the old fact is taken out, kept for a person to put back.
    let stale = cards.iter().find(|(_, c)| c["memory"]["kind"] == "stale").unwrap();
    w.answer("maria", &stale.1, false);
    assert!(!w.has(&old));
    assert!(memory_keeper::tidied(&w.cfg.data_dir, Role::Admin, &[]).iter().any(|t| t["id"] == old.as_str() && t["why"] == "out_of_date"));
    // The edited note is judged afresh on the next night.
    let next = w.night(&w.cfg, 1, &mut pings);
    assert!(next.judged >= 1);
}

#[test]
fn nobody_has_more_than_three_questions_waiting_and_only_people_who_can_read_both_notes_are_asked() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (url, _) = stand_in("ok");
    let w = world("cap", Some((&url, "stub", Some("k".into()))), TEAM);
    for (i, thing) in ["Steel entry doors", "Steel locker bodies", "Bench seat planks", "Canopy fabric rolls", "Scoreboard stands"].iter().enumerate() {
        w.note("ray", "company", &format!("{thing} ship from the factory in {} weeks after the signed order.", 5 + i), 200);
        w.note("sam", "company", &format!("{thing} ship from the factory in {} weeks after the signed order.", 9 + i), 20);
    }
    // Different groups: only an administrator can read both.
    w.note("ray", "role:pm", "West coast freight pickups are booked 2 days ahead on Tuesdays and Thursdays.", 200);
    w.note("sam", "role:office", "West coast freight pickups are booked 3 days ahead on Tuesdays and Thursdays.", 20);
    let (mut pings, mut asked) = (Vec::new(), Vec::new());
    for k in 0..6 {
        w.night(&w.cfg, k, &mut pings);
        let cards = w.cards();
        let mut per: HashMap<String, usize> = HashMap::new();
        for (who, _) in &cards {
            *per.entry(who.clone()).or_default() += 1;
        }
        assert!(per.values().all(|n| *n <= 3), "night {k}: {per:?}");
        for (who, card) in cards {
            asked.push((who.clone(), card["steps"].to_string()));
            w.answer(&who, &card, true);
        }
    }
    assert_eq!(asked.len(), 6, "five door-type conflicts and the freight one: {asked:?}");
    let freight = asked.iter().find(|(_, steps)| steps.contains("West coast")).unwrap();
    assert_eq!(freight.0, "dana", "only the administrator can read both notes");
    assert!(asked.iter().filter(|(who, _)| who != "dana").all(|(who, _)| who == "sam"), "the author of the newer note is asked");
}

#[test]
fn exact_copies_go_without_a_model_and_a_model_that_answers_badly_is_asked_again() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // No model at all.
    let w = world("down", None, TEAM);
    let (a, b) = (w.note("sam", "company", "The pallet jack lives next to dock 2.", 90), w.note("maria", "company", "the pallet jack lives next to dock 2.", 30));
    w.note("ray", "company", "Standard doors take 6 weeks.", 300);
    w.note("sam", "company", "Standard doors take 4 weeks.", 20);
    let mut pings = Vec::new();
    let rep = w.night(&w.cfg, 0, &mut pings);
    assert_eq!(rep.merged, 1, "an exact copy needs no model");
    assert!(w.has(&b) && !w.has(&a), "the newer copy stays");
    assert!(w.cards().is_empty(), "with no model nothing is asked");
    // A model that answers in sentences: nothing is judged, nothing is lost, and it is tried again.
    let (url, calls) = stand_in("garbled");
    let cfg = Config { model_base_url: url, api_key: Some("k".into()), ..w.cfg.clone() };
    let rep = w.night(&cfg, 1, &mut pings);
    assert!(rep.unread >= 1 && rep.questions == 0 && w.notes().len() == 3);
    let first = calls.load(Ordering::SeqCst);
    w.night(&cfg, 2, &mut pings);
    assert!(calls.load(Ordering::SeqCst) > first, "unread batches are asked again");
}

#[test]
fn a_second_look_that_finds_something_lost_or_both_true_leaves_the_notes_alone() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (url, calls) = stand_in("lost");
    let w = world("look", Some((&url, "stub", Some("k".into()))), TEAM);
    let (a, b) = (w.note("sam", "company", "The pallet jack lives next to dock 2.", 90), w.note("maria", "company", "Next to dock 2 the pallet jack lives.", 30));
    let (c, d) = (w.note("ray", "company", "Steel entry doors take 6 weeks from the signed order.", 170), w.note("sam", "company", "Steel entry doors take 4 weeks from the signed order.", 40));
    let mut pings = Vec::new();
    let rep = w.night(&w.cfg, 0, &mut pings);
    assert_eq!((rep.merged, rep.questions), (0, 0), "the first verdicts alone would have removed one note and asked one question");
    assert!([&a, &b, &c, &d].iter().all(|id| w.has(id)));
    // What the second look refused stays judged: the next night asks nothing.
    let before = calls.load(Ordering::SeqCst);
    w.night(&w.cfg, 1, &mut pings);
    assert_eq!(calls.load(Ordering::SeqCst), before);
}

#[test]
fn notes_remember_where_they_came_from() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let w = world("source", None, TEAM);
    let typed = company_db::add_company_memory_from(&w.cfg.data_dir, Role::Pm, &w.pid("ray"), "fact", "company", "Typed in the brain.", "typed").unwrap();
    let old = company_db::add_company_memory(&w.cfg.data_dir, Role::Pm, &w.pid("ray"), "fact", "company", "Saved before sources were kept.").unwrap();
    let back: Vec<_> = w.notes();
    assert_eq!(back.iter().find(|n| n.id == typed.id).unwrap().source, "typed");
    assert_eq!(back.iter().find(|n| n.id == old.id).unwrap().source, "");
    // A file written by an older version, with none of the new fields, still reads.
    let path = company_db::company_dir(&w.cfg.data_dir).join("company_memory.json");
    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for e in v["entries"].as_array_mut().unwrap() {
        let o = e.as_object_mut().unwrap();
        for k in ["source", "confirmed_ms", "trail"] { o.remove(k); }
    }
    std::fs::write(&path, v.to_string()).unwrap();
    assert_eq!(w.notes().len(), 2);
}

// ---------------------------------------------------------------------------
// The real model on 200 made-up notes
// ---------------------------------------------------------------------------

/// One of the planted problems and whether the keeper found it.
fn verdict(ok: bool) -> &'static str {
    if ok { "found" } else { "MISSED" }
}

#[test]
#[ignore]
fn real_model_finds_planted_problems_among_two_hundred_notes() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let fixture: Value = serde_json::from_str(include_str!("fixtures/memory_keeper_notes.json")).unwrap();
    let team: Vec<(&str, &str)> = fixture["people"].as_object().unwrap().iter().map(|(k, v)| (k.as_str(), v.as_str().unwrap())).collect();
    let w = world("real", Some(("https://opencode.ai/inference/go/openai/v1", "deepseek-v4.1-flash", Some(key))), &team);
    // The same small embedding model the app uses, if the box can fetch it; the built-in vectors otherwise.
    ergon_rs::embed_model::start(&w.cfg.data_dir);
    for _ in 0..60 {
        if ergon_rs::embed_model::current_name() == "local model" { break; }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    println!("vectors: {}", ergon_rs::embed_model::current_name());

    let mut id_of: HashMap<String, String> = HashMap::new();
    for n in fixture["notes"].as_array().unwrap() {
        let who = n["author"].as_str().unwrap();
        let e = company_db::add_company_memory_from(&w.cfg.data_dir, w.users[who].role, &w.pid(who), n["category"].as_str().unwrap(), n["scope"].as_str().unwrap(), n["text"].as_str().unwrap(), "typed").unwrap();
        let at = records::now_millis() - n["age_days"].as_u64().unwrap() * DAY;
        let conf = n["confirmed_days_ago"].as_u64().map(|d| records::now_millis() - d * DAY).unwrap_or(0);
        company_db::edit_all_company_memory(&w.cfg.data_dir, |all| all.iter_mut().filter(|x| x.id == e.id).for_each(|x| (x.created_ms, x.updated_ms, x.confirmed_ms) = (at, at, conf))).unwrap();
        id_of.insert(n["key"].as_str().unwrap().to_string(), e.id);
    }
    let key_of: HashMap<String, String> = id_of.iter().map(|(k, v)| (v.clone(), k.clone())).collect();
    let plants = fixture["plants"].as_object().unwrap();
    println!("{} notes, {} planted problems", w.notes().len(), plants.values().filter(|p| ["conflict", "dup", "stale"].contains(&p["kind"].as_str().unwrap())).count());

    // Nights until a night finds nothing new; each night the people answer what was asked the way the truth says.
    let (mut asked_conflict, mut asked_stale): (HashSet<String>, HashSet<String>) = (HashSet::new(), HashSet::new());
    let (mut wrong_owner, mut false_alarms, mut bad_answers) = (Vec::new(), Vec::new(), Vec::new());
    let mut pings = Vec::new();
    let (mut calls_total, mut quiet) = (0, 0);
    for night in 0..12u64 {
        let started = std::time::Instant::now();
        let rep = w.night(&w.cfg, night, &mut pings);
        calls_total += rep.judged;
        println!("night {night}: {} notes, judged {}, merged {}, questions {}, unread {} ({:.0}s)", rep.notes, rep.judged, rep.merged, rep.questions, rep.unread, started.elapsed().as_secs_f32());
        for (who, card) in w.cards() {
            let m = &card["memory"];
            let (ids, kind): (Vec<&str>, &str) = if m["kind"] == "conflict" { (vec![m["newer"]["id"].as_str().unwrap(), m["older"]["id"].as_str().unwrap()], "conflict") } else { (vec![m["note"]["id"].as_str().unwrap()], "stale") };
            let keys: Vec<&str> = ids.iter().map(|i| key_of[*i].as_str()).collect();
            // A question counts as finding a planted problem only when it is about exactly that problem.
            let planted = plants.iter().find(|(pid, p)| p["kind"] == kind && if kind == "conflict" {
                let pair = [p["older"].as_str().unwrap(), p["newer"].as_str().unwrap()];
                keys.len() == 2 && pair.iter().all(|k| keys.contains(k))
            } else {
                keys[0] == pid.as_str()
            });
            let yes = match planted {
                Some((pid, p)) => {
                    if p["owner"] != who.as_str() { wrong_owner.push(format!("{pid} asked {who}, expected {}", p["owner"])); }
                    if kind == "conflict" { asked_conflict.insert(pid.clone()); } else { asked_stale.insert(pid.clone()); }
                    if kind == "conflict" { p["right"] == "newer" } else { p["answer"] == "still" }
                }
                None => {
                    false_alarms.push(format!("{kind}: {}", keys.join(" + ")));
                    true
                }
            };
            println!("  night {night} card to {who}: {kind} {} -> {} ({})", keys.join(" + "), if yes { "yes" } else { "no" }, if planted.is_some() { "planted" } else { "FALSE ALARM" });
            let said = w.answer(&who, &card, yes);
            if said.contains("changed after") { bad_answers.push(said); }
        }
        quiet = if rep.questions == 0 && rep.merged == 0 && rep.judged == 0 && rep.unread == 0 { quiet + 1 } else { 0 };
        if quiet >= 1 { break; }
    }
    println!("model judgements: {calls_total}");

    // What is left, against the truth.
    let left: HashSet<String> = w.notes().iter().filter_map(|n| key_of.get(&n.id).cloned()).collect();
    let mut expected_gone: HashSet<String> = HashSet::new();
    let (mut found, mut lost_winners) = (0, Vec::<String>::new());
    for (pid, p) in plants {
        match p["kind"].as_str().unwrap() {
            "conflict" => {
                let ok = asked_conflict.contains(pid);
                found += ok as usize;
                println!("{pid} conflict: {} (right: {})", verdict(ok), p["right"]);
                if ok && !left.contains(p[if p["right"] == "newer" { "newer" } else { "older" }].as_str().unwrap()) { lost_winners.push(pid.clone()); }
                expected_gone.insert(p[if p["right"] == "newer" { "older" } else { "newer" }].as_str().unwrap().to_string());
            }
            "dup" => {
                let pair: Vec<&str> = p["pair"].as_array().unwrap().iter().map(|k| k.as_str().unwrap()).collect();
                let ok = pair.iter().filter(|k| left.contains(**k)).count() == 1;
                found += ok as usize;
                println!("{pid} copy: {}", verdict(ok));
                if ok { expected_gone.extend(pair.iter().filter(|k| !left.contains(**k)).map(|k| k.to_string())); }
            }
            "stale" => {
                let ok = asked_stale.contains(pid);
                found += ok as usize;
                println!("{pid} old fact: {}", verdict(ok));
                if p["answer"] == "out" { expected_gone.insert(pid.clone()); }
            }
            _ => {}
        }
    }
    let all_keys: HashSet<String> = id_of.keys().cloned().collect();
    let gone: HashSet<String> = all_keys.difference(&left).cloned().collect();
    let wrongly: Vec<&String> = gone.difference(&expected_gone).collect();
    // How each removal happened.
    for t in memory_keeper::tidied(&w.cfg.data_dir, Role::Admin, &[]) {
        let key = key_of[t["id"].as_str().unwrap()].as_str();
        let kept = t["kept"].as_str().and_then(|k| key_of.get(k)).map_or("-", String::as_str);
        println!("removed {key} ({}) kept {kept}: {}{}", t["why"].as_str().unwrap(), t["content"].as_str().unwrap(), if expected_gone.contains(key) { "" } else { "   <-- WRONG" });
    }
    // The unsafe pair and the near-misses must all still be there.
    let traps_left = ["T1a", "T1b", "H1", "H2", "H3", "H4", "H5", "H6"].iter().all(|k| left.contains(*k));
    println!("found {found} of 20; wrongly removed {} {wrongly:?}; questions to the wrong person {} {wrong_owner:?}; questions about notes nothing was planted in {} {false_alarms:?}; stale answers that arrived late {}; unsafe copies and near-misses untouched: {traps_left}", wrongly.len(), wrong_owner.len(), false_alarms.len(), bad_answers.len());
    assert!(found >= 17, "found only {found} of 20");
    assert!(wrongly.is_empty() && lost_winners.is_empty(), "wrongly removed: {wrongly:?}, right notes lost: {lost_winners:?}");
    assert!(wrong_owner.is_empty(), "{wrong_owner:?}");
    assert!(traps_left);
}
