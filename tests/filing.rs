//! The filing clerk: every company file and imported table gets a category by itself, a person's
//! pick always wins, and nothing is moved or shown to anyone new. The model is a stand-in that
//! answers by keyword and writes down what it was sent.

use ergon_rs::auth::Role;
use ergon_rs::{filing, import, shared_files, Config};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A model that files by keyword, or is down (`"down"`), or answers with the wrong number of categories (`"garbled"`),
/// or in plain sentences (`"prose"`), or takes two seconds to answer (`"slow"`).
/// Returns its address, what it was sent and how many calls it got.
fn clerk(mode: &str) -> (String, Arc<Mutex<Vec<String>>>, Arc<AtomicUsize>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", l.local_addr().unwrap());
    let (seen, calls) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
    let (s, c, mode) = (seen.clone(), calls.clone(), mode.to_string());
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
            let list = sent["messages"].as_array().and_then(|m| m.last()).and_then(|m| m["content"].as_str()).unwrap_or("").to_string();
            s.lock().unwrap().push(list.clone());
            c.fetch_add(1, Ordering::SeqCst);
            let items: Vec<String> = list.split("\n").fold(Vec::new(), |mut v, line| {
                if line.chars().next().is_some_and(|c| c.is_ascii_digit()) { v.push(line.to_lowercase()); } else if let Some(last) = v.last_mut() { last.push_str(&line.to_lowercase()); }
                v
            });
            let cats: Vec<&str> = items.iter().map(|t| if t.contains("quote") { "Quotes & estimates" } else if t.contains("payroll") { "people and hr" } else if t.contains("invoice") { "Invoices & payments" } else { "Reports & notes" }).collect();
            let cats = if mode == "garbled" { vec![] } else { cats };
            if mode == "slow" { std::thread::sleep(std::time::Duration::from_secs(2)); }
            let said = if mode == "prose" { "These all look like quotes to me!".to_string() } else { json!({"categories": cats}).to_string() };
            let out = if mode == "down" { "oops".to_string() } else {
                json!({"choices": [{"message": {"role": "assistant", "content": said}}], "usage": {"prompt_tokens": 1, "completion_tokens": 1}}).to_string()
            };
            let code = if mode == "down" { "500 Internal Server Error" } else { "200 OK" };
            let _ = (&st).write_all(format!("HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len()).as_bytes());
        }
    });
    (url, seen, calls)
}

fn env(tag: &str, model: Option<&str>) -> (Config, std::path::PathBuf) {
    let root = std::env::temp_dir().join(format!("ergon-filing-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let cfg = Config {
        data_dir: root.join("data"),
        workspace_dir: root.join("w"),
        memory_path: root.join("data/memory.md"),
        model_base_url: model.unwrap_or("http://127.0.0.1:9/v1").to_string(),
        model_id: "stub".into(),
        api_key: model.map(|_| "k".to_string()),
    };
    cfg.ensure_dirs().unwrap();
    let data = cfg.data_dir.clone();
    (cfg, data)
}

fn category_of(root: &std::path::Path, role: Role, path: &str) -> Value {
    shared_files::list(root, role, "ada", path).first().map(|f| f["category"].clone()).unwrap_or(Value::Null)
}

#[test]
fn files_are_filed_by_the_model_and_a_persons_pick_sticks() {
    let (url, seen, _) = clerk("ok");
    let (cfg, root) = env("model", Some(&url));
    let admin = Role::Admin;
    shared_files::write(&root, admin, "ada", "Lakeside-bleachers.txt", b"Quote for 12 rows of bleachers", None).unwrap();
    shared_files::write(&root, admin, "ada", "payroll-nov.txt", b"SECRET-SALARY-DATA", Some(&json!(["office"]))).unwrap();
    shared_files::write(&root, admin, "ada", "misc/notes.txt", b"thoughts about the warehouse", None).unwrap();
    assert!(category_of(&root, admin, "notes").is_null(), "a new file starts unsorted");

    assert_eq!(filing::sweep(&cfg, &root), 3);
    assert_eq!(category_of(&root, admin, "Lakeside"), "Quotes & estimates");
    assert_eq!(shared_files::list(&root, admin, "ada", "quotes &").len(), 1, "searching a category name finds what is filed there");
    assert_eq!(category_of(&root, admin, "payroll"), "People & HR", "an answer like \"people and hr\" is read as the category");
    assert_eq!(category_of(&root, admin, "notes"), "Reports & notes");
    let sent = seen.lock().unwrap().join("\n");
    assert!(sent.contains("payroll-nov.txt") && !sent.contains("SECRET-SALARY-DATA"), "a role-limited file is judged by name alone: {sent}");
    assert!(sent.contains("12 rows of bleachers"), "an open file is judged by its opening words");
    assert_eq!(shared_files::list(&root, admin, "ada", "").len(), 3, "nothing was moved or lost");

    // A person's pick sticks, even over a later clerk run and a save over the file.
    shared_files::categorize(&root, admin, "ada", "misc/notes.txt", filing::parse_choice("customers").unwrap()).unwrap();
    shared_files::write(&root, admin, "ada", "misc/notes.txt", b"new quote text", None).unwrap();
    filing::sweep(&cfg, &root);
    assert_eq!(category_of(&root, admin, "notes"), "Customers & contacts");
    // Clearing it hands the file back to the clerk.
    shared_files::categorize(&root, admin, "ada", "misc/notes.txt", None).unwrap();
    assert!(category_of(&root, admin, "notes").is_null());
    filing::sweep(&cfg, &root);
    assert_eq!(category_of(&root, admin, "notes"), "Quotes & estimates");

    // Only a person who can see a file can file it, and only real categories are accepted.
    assert!(shared_files::categorize(&root, Role::Member, "bob", "payroll-nov.txt", Some("Other")).is_err());
    assert!(filing::parse_choice("Spaceships").is_err());
}

#[test]
fn without_a_model_names_decide_and_the_model_files_them_again_later() {
    let (cfg, root) = env("rules", None);
    shared_files::write(&root, Role::Admin, "ada", "invoice-0042.txt", b"quote total due", None).unwrap();
    shared_files::write(&root, Role::Admin, "ada", "scan-0007.txt", b"nothing helpful", None).unwrap();
    assert_eq!(filing::sweep(&cfg, &root), 2);
    assert_eq!(category_of(&root, Role::Admin, "invoice"), "Invoices & payments");
    assert_eq!(category_of(&root, Role::Admin, "scan"), "Other");

    let (url, _, _) = clerk("ok");
    let (with_model, _) = env("rules2", Some(&url));
    filing::sweep(&with_model, &root);
    assert_eq!(category_of(&root, Role::Admin, "invoice"), "Quotes & estimates", "the model reads the content and takes over from the name rules");
    assert_eq!(category_of(&root, Role::Admin, "scan"), "Reports & notes");
}

#[test]
fn a_model_that_is_down_costs_one_try_and_everything_is_filed_by_name_at_once() {
    let (url, _, calls) = clerk("down");
    let (cfg, root) = env("down", Some(&url));
    for i in 0..25 {
        shared_files::write(&root, Role::Admin, "ada", &format!("report-{i}.txt"), b"x", None).unwrap();
    }
    assert_eq!(filing::sweep(&cfg, &root), 25, "all 25 are filed, not just the first batch");
    // One batch is tried (the model layer retries it a few times); the other two batches are not asked at all.
    assert!(calls.load(Ordering::SeqCst) < 8, "asked {} times", calls.load(Ordering::SeqCst));
    assert_eq!(category_of(&root, Role::Admin, "report-24"), "Reports & notes", "filed by name meanwhile");
    assert!((0..25).all(|i| !category_of(&root, Role::Admin, &format!("report-{i}.")).is_null()));
}

#[test]
fn a_batch_the_model_answers_badly_is_filed_by_name_and_given_up_on_after_three_tries() {
    let (url, _, calls) = clerk("garbled");
    let (cfg, root) = env("garbled", Some(&url));
    shared_files::write(&root, Role::Admin, "ada", "invoice-1.txt", b"x", None).unwrap();
    for run in 1..=5 {
        filing::sweep(&cfg, &root);
        assert_eq!(category_of(&root, Role::Admin, "invoice-1"), "Invoices & payments", "filed by name after run {run}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 3, "asked on the first run and twice more, then left alone");
}

#[test]
fn an_answer_in_plain_sentences_counts_as_a_bad_answer_not_as_the_model_being_down() {
    let (url, _, calls) = clerk("prose");
    let (cfg, root) = env("prose", Some(&url));
    shared_files::write(&root, Role::Admin, "ada", "invoice-1.txt", b"x", None).unwrap();
    for run in 1..=5 {
        filing::sweep(&cfg, &root);
        assert_eq!(category_of(&root, Role::Admin, "invoice-1"), "Invoices & payments", "filed by name after run {run}");
    }
    assert_eq!(calls.load(Ordering::SeqCst), 3, "asked three times, then left alone (not at every check, for ever)");
}

#[test]
fn a_new_file_has_its_place_by_name_at_once_while_a_slow_model_still_thinks() {
    let (url, _, _) = clerk("slow");
    let (cfg, root) = env("slow", Some(&url));
    shared_files::write(&root, Role::Admin, "ada", "Copy of Book1.txt", b"x", None).unwrap();
    let (c2, r2) = (cfg.clone(), root.clone());
    std::thread::spawn(move || filing::sweep(&c2, &r2)); // waits its turn behind other tests' runs, as a real run would
    let wait_for_any = || (0..400).map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); category_of(&root, Role::Admin, "Book1") }).find(|c| !c.is_null());
    assert_eq!(wait_for_any().unwrap(), "Other", "the first place it gets is by name, not left under 'Just added' while the model is busy");
    let sorting = |name: &str| shared_files::list(&root, Role::Admin, "ada", name).first().map(|f| f["sorting"] == true);
    assert_eq!(sorting("Book1"), Some(true), "the list says this place is only a first guess, so the screen keeps looking");
    // A file that arrives while the model is still busy with the first one is not left waiting either.
    shared_files::write(&root, Role::Admin, "ada", "Copy of Book2.txt", b"x", None).unwrap();
    filing::kick(&cfg, &root);
    let second = (0..60).map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); category_of(&root, Role::Admin, "Book2") }).find(|c| !c.is_null());
    assert_eq!(second.unwrap(), "Other", "named at once although a run is going");
    let later = (0..160).map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); category_of(&root, Role::Admin, "Book1") }).find(|c| c == "Reports & notes");
    assert!(later.is_some(), "then the model's answer replaces it");
    assert_eq!(sorting("Book1"), Some(false), "and it is no longer a guess");
}

#[test]
fn imported_tables_are_filed_by_name_and_columns_and_keep_their_category() {
    let (url, seen, _) = clerk("ok");
    let (cfg, root) = env("tables", Some(&url));
    std::fs::write(cfg.workspace_dir.join("old.csv"), "invoice no,customer,total\nINV-1,Maple Grove,SECRET-ROW-VALUE\n").unwrap();
    import::import_records(&cfg, &root, Role::Admin, "ada", &json!({"source": "old-books", "file": "old.csv"})).unwrap();
    filing::sweep(&cfg, &root);

    let table = |role| import::query(&root, role, "imports", None, 10).unwrap().1.into_iter().find(|t| t["source"] == "old-books").unwrap();
    assert_eq!(table(Role::Admin)["category"], "Invoices & payments");
    let sent = seen.lock().unwrap().join("\n");
    assert!(sent.contains("invoice no, customer, total") && !sent.contains("SECRET-ROW-VALUE"), "only the name and columns are sent: {sent}");

    let listed = shared_files::listing(&root, Role::Admin, "ada", "", "invoices");
    assert_eq!(listed["tables"][0]["source"], "old-books");
    assert!(shared_files::listing(&root, Role::Installer, "bob", "", "")["tables"].as_array().unwrap().is_empty(), "roles that cannot read imported data never see its tables");

    import::categorize(&root, Role::Admin, "old-books", Some("Customers & contacts")).unwrap();
    import::import_records(&cfg, &root, Role::Admin, "ada", &json!({"source": "old-books", "file": "old.csv"})).unwrap();
    filing::sweep(&cfg, &root);
    assert_eq!(table(Role::Admin)["category"], "Customers & contacts", "a person's pick survives importing the table again");
    assert!(import::categorize(&root, Role::Installer, "old-books", None).is_err());

    // The note that tells agents the table exists is only for the roles that may read imported data.
    let notes = |role| ergon_rs::company_db::list_company_memory_for(&root, role, &[]).into_iter().filter(|e| e.content.contains("old-books")).count();
    assert_eq!((notes(Role::Office), notes(Role::Installer), notes(Role::Member)), (1, 0, 0));
}

#[test]
fn the_agent_tool_lists_categories_and_files_on_request() {
    let (cfg, root) = env("tool", None);
    shared_files::write(&root, Role::Admin, "ada", "price-list.txt", b"2026 prices", None).unwrap();
    filing::sweep(&cfg, &root);
    let ask = |args: Value| shared_files::tool(&cfg, &root, Role::Admin, "ada", &args).map(|s| serde_json::from_str::<Value>(&s).unwrap());
    assert_eq!(ask(json!({"action": "list"})).unwrap()["files"][0]["category"], "Products & prices");
    ask(json!({"action": "categorize", "path": "price-list.txt", "category": "Contracts and legal"})).unwrap();
    assert_eq!(ask(json!({"action": "list", "category": "contracts"})).unwrap()["files"][0]["path"], "price-list.txt");
    assert!(ask(json!({"action": "list", "category": "orders"})).unwrap()["files"].as_array().unwrap().is_empty());
    assert!(ask(json!({"action": "categorize", "path": "price-list.txt", "category": "Spaceships"})).is_err());
    // Saved under the category the person named: that is their pick, and Ergon leaves it.
    ask(json!({"action": "write", "path": "terms.txt", "content": "price list for 2026", "category": "contracts"})).unwrap();
    assert_eq!(category_of(&root, Role::Admin, "terms"), "Contracts & legal");
    filing::sweep(&cfg, &root);
    assert_eq!(category_of(&root, Role::Admin, "terms"), "Contracts & legal");
    // A made-up category on a save (an agent copying a placeholder) saves the file and leaves the filing to Ergon.
    let kept = ask(json!({"action": "write", "path": "x.txt", "content": "x", "category": "..."})).unwrap();
    assert!(kept["saved"]["category"].is_null(), "{kept}");
    filing::sweep(&cfg, &root);
    assert_eq!(category_of(&root, Role::Admin, "x.txt"), "Other", "Ergon filed it by name (this box has no model), nobody locked it");
}
