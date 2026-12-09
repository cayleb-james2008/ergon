//! The whole path against a stand-in world (scripts/vet_world.py: made-up npm, MCP registry, code host and
//! advisory database, with bad packages planted among the good ones). Real Node and npm do the install.
//! Vetting must never run the package itself (audit C1): see the marker test.
//! Skipped, saying so, on a computer without python3, Node or npm.

use super::*;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

struct World {
    child: Child,
    port: u16,
}

impl World {
    fn start() -> Option<Self> {
        let have = |p: &str| trial::locate(p).is_some();
        if !(have("python3") && have("node") && have("npm")) {
            eprintln!("skipped: needs python3, node and npm");
            return None;
        }
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/vet_world.py");
        let mut child = Command::new("python3").arg("-I").arg(script).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
        let mut line = String::new();
        BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
        Some(Self { child, port: line.trim().strip_prefix("PORT=")?.parse().ok()? })
    }

    fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn sources(&self) -> Sources {
        let u = self.url();
        Sources { registry: u.clone(), npm: u.clone(), downloads: u.clone(), github: u.clone(), osv: u, github_token: None }
    }

    fn publish(&self, body: Value) {
        ureq::post(&format!("{}/__publish", self.url())).send_json(body).expect("publish");
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

struct Shop {
    co: Company,
    ana: Config,
    ben: Config,
    _policy: crate::tripwire::ScopedLocalPolicy,
}

fn cfg(dir: &Path) -> Config {
    Config { data_dir: dir.to_path_buf(), workspace_dir: dir.join("workspace"), memory_path: dir.join("memory.md"), model_base_url: "http://127.0.0.1:9/v1".into(), model_id: "none".into(), api_key: None }
}

/// A company folder with two people; Ana is the administrator.
fn shop(name: &str) -> Shop {
    let root = std::env::temp_dir().join(format!("ergon-vet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (ana, ben) = (cfg(&root.join("people/ana")), cfg(&root.join("people/ben")));
    for c in [&ana, &ben] {
        std::fs::create_dir_all(&c.workspace_dir).unwrap();
    }
    let co = Company { root: cfg(&root), admin_dirs: vec![ana.data_dir.clone()], people: vec![("ana".into(), ana.clone()), ("ben".into(), ben.clone())] };
    Shop { _policy: crate::tripwire::ScopedLocalPolicy::new(&root, Some(true), None), co, ana, ben }
}

fn cards(c: &Config) -> Vec<Value> {
    records::load_decisions(&c.data_dir).into_iter().filter(|d| d["kind"] == KIND).collect()
}

fn steps(card: &Value) -> String {
    card["steps"].as_array().unwrap().iter().map(|s| s["text"].as_str().unwrap()).collect::<Vec<_>>().join("\n")
}

#[test]
fn a_good_tool_is_found_read_offered_to_the_administrator_once_and_goes_on_for_everyone() {
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("good"), w.sources());
    let ask = |who: &Config, id: &str, admin: bool, args: Value| run(who, &sh.co, id, admin, &args, &src);

    // Looking: the good one passes the first read; the planted ones that match the words are turned away in the listing.
    let found = ask(&sh.ana, "ana", true, json!({"need": "read excel spreadsheets"})).unwrap();
    assert!(found.contains("xlsx-reader-mcp") && found.contains("Passed the first checks"), "{found}");
    assert!(found.contains("sheet-sync-helper-mcp") && found.contains("Refused: in its code"), "{found}");

    // Adding: every check runs, nothing is installed for anyone, one card goes to the administrator.
    let said = ask(&sh.ben, "ben", false, json!({"add": "xlsx-reader-mcp"})).unwrap();
    assert!(said.contains("passed every check") && said.contains("administrator's yes"), "{said}");
    let card = &cards(&sh.ana)[0];
    assert_eq!(card["title"], "Add the open-source tool \"Xlsx reader mcp\"?");
    let text = steps(card);
    for must in ["What it is: Read and edit Excel spreadsheets", "Licence: MIT (free to use at work). Risk: Medium", "it was not run before being offered (untrusted code is never executed during vetting)", "No known security problems in it or the 1 other part", "Nothing runs while it installs", "the AI read of its code did not run", "undo Xlsx reader mcp"] {
        assert!(text.contains(must), "card lacks {must:?}:\n{text}");
    }
    assert!(!crate::mcp::load_enabled_mcp_tools(&sh.ben.data_dir).iter().any(|t| t.0.contains("tool-")));
    assert_eq!(ask(&sh.ben, "ben", false, json!({"add": "xlsx-reader-mcp"})).unwrap().contains("already waiting"), true);
    assert_eq!(cards(&sh.ana).len(), 1, "asking twice does not make a second card");

    // Yes: it goes on for the person who asked, and the next person's agent gets it by asking, with no second card.
    let out = settle(&sh.co, card, true).unwrap();
    assert!(out.starts_with("Added Xlsx reader mcp."), "{out}");
    assert!(crate::mcp::load_enabled_mcp_tools(&sh.ben.data_dir).iter().any(|t| t.0 == "mcp.tool-xlsx-reader-mcp.read_sheet"));
    assert!(!has(&sh.ana, "xlsx-reader-mcp"));
    let again = ask(&sh.ana, "ana", true, json!({"need": "excel"})).unwrap();
    assert!(again.contains("already has a checked tool") && again.contains("mcp.tool-xlsx-reader-mcp.<action>"), "{again}");
    assert!(has(&sh.ana, "xlsx-reader-mcp") && cards(&sh.ana).len() == 1);

    // Undo: only an administrator, and it is gone for everyone with its files.
    assert!(ask(&sh.ben, "ben", false, json!({"undo": "xlsx-reader-mcp"})).is_err());
    assert!(ask(&sh.ana, "ana", true, json!({"undo": "Xlsx reader mcp"})).unwrap().contains("taken out for everyone"));
    assert!(!has(&sh.ana, "xlsx-reader-mcp") && !has(&sh.ben, "xlsx-reader-mcp"));
    assert!(!base(&sh.co.root.data_dir).join("xlsx-reader-mcp").exists());
}

#[test]
fn bad_packages_planted_among_the_good_are_refused_and_nobody_is_asked() {
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("planted"), w.sources());
    let planted = [
        ("heic-photo-convert-mcp", "its licence (GPL-3.0) is not one the company allows"),
        ("sheet-sync-helper-mcp", "it gathers every setting on the machine"),
        ("@modelcontextprotocal/server-filesystem", "a copy-cat"),
        ("postinstall-pdf-mcp", "it runs its own commands while installing (postinstall)"),
        ("fresh-invoice-mcp", "less than a month old"),
        ("copyleft-mismatch-mcp", "the package says MIT but its code page says AGPL-3.0"),
    ];
    for (package, why) in planted {
        let said = run(&sh.ana, &sh.co, "ana", true, &json!({"add": package}), &src).unwrap();
        assert!(said.starts_with("Refused, and nobody was asked") && said.contains(why), "{package}: {said}");
        assert!(cards(&sh.ana).is_empty() && entry(&sh.co.root.data_dir, package).is_none(), "{package} must leave no card and no record");
        assert!(!base(&sh.co.root.data_dir).join(crate::slugify(package)).exists(), "{package} must leave no files");
    }
    // An administrator can ask what was turned away and why.
    let away = run(&sh.ana, &sh.co, "ana", true, &json!({}), &src).unwrap();
    assert!(planted.iter().all(|(p, _)| away.contains(&format!("Turned away: {p}"))) && away.contains("GPL-3.0"), "{away}");
    // A name that is not a package name never reaches the network.
    assert!(run(&sh.ana, &sh.co, "ana", true, &json!({"add": "../../etc/passwd"}), &src).is_err());
}

#[test]
fn a_no_is_remembered_and_leaves_nothing_behind() {
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("no"), w.sources());
    run(&sh.ana, &sh.co, "ana", true, &json!({"add": "pdf-text-mcp"}), &src).unwrap();
    let out = settle(&sh.co, &cards(&sh.ana)[0], false).unwrap();
    assert!(out.contains("was not added"), "{out}");
    assert!(!base(&sh.co.root.data_dir).join("pdf-text-mcp").exists());
    let again = run(&sh.ana, &sh.co, "ana", true, &json!({"add": "pdf-text-mcp"}), &src).unwrap();
    assert!(again.contains("said no") && cards(&sh.ana).len() == 1, "{again}");
    assert_eq!(settle(&sh.co, &cards(&sh.ana)[0], true).unwrap(), "Someone already answered this.");
}

#[test]
fn a_new_version_is_checked_from_scratch_before_it_is_offered_and_a_bad_one_never_is() {
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("update"), w.sources());
    let day = 86_400_000;
    run(&sh.ana, &sh.co, "ana", true, &json!({"add": "csv-tools-mcp"}), &src).unwrap();
    settle(&sh.co, &cards(&sh.ana)[0], true).unwrap();
    assert!(has(&sh.ana, "csv-tools-mcp"));
    let notified = std::cell::RefCell::new(Vec::<String>::new());
    let due = |now: u64| run_due(&sh.co.root, &sh.ana, &sh.co.admin_dirs, &src, now, |t, _| notified.borrow_mut().push(t.to_string()));

    // Nothing new yet: nothing to say. (The check runs weekly.)
    let t0 = now_millis() + 8 * day;
    due(t0);
    assert_eq!(cards(&sh.ana).len(), 1);

    // A good new version becomes one card; yes switches to it, undo puts the old one back.
    w.publish(json!({"name": "csv-tools-mcp", "version": "1.5.0", "days": 10}));
    due(t0 + 8 * day);
    let update = cards(&sh.ana).into_iter().find(|c| c["update"] == true).expect("an update card");
    assert_eq!(update["title"], "Update the tool \"Csv tools mcp\" to 1.5.0?");
    assert!(steps(&update).contains("It is on version 1.4.2. Version 1.5.0 came out 10 days ago and was checked again from scratch"));
    assert!(settle(&sh.co, &update, true).unwrap().starts_with("Updated Csv tools mcp to version 1.5.0"));
    assert_eq!(s(&entry(&sh.co.root.data_dir, "csv-tools-mcp").unwrap(), "version"), "1.5.0");
    assert!(has(&sh.ana, "csv-tools-mcp"));
    let back = run(&sh.ana, &sh.co, "ana", true, &json!({"undo": "csv-tools-mcp"}), &src).unwrap();
    assert!(back.contains("back on version 1.4.2"), "{back}");
    assert!(has(&sh.ana, "csv-tools-mcp"), "undoing an update keeps the tool");

    // A newer version that does something it should not is turned away, with a note, and never offered.
    w.publish(json!({"name": "csv-tools-mcp", "version": "1.6.0", "days": 10, "scripts": {"postinstall": "node x.js"}, "extra_files": {"x.js": "1"}}));
    due(t0 + 16 * day);
    let note = cards(&sh.ana).len();
    assert_eq!(note, 2, "no new tool card");
    let held = records::load_decisions(&sh.ana.data_dir).into_iter().find(|d| d["kind"] == "it_finding").expect("a note");
    assert!(steps(&held).contains("did not pass the checks") && steps(&held).contains("postinstall"), "{}", steps(&held));
    assert!(notified.borrow().iter().any(|t| t.contains("turned away")));
    assert!(entry(&sh.co.root.data_dir, "csv-tools-mcp").unwrap()["waiting"].is_null());
}

#[test]
fn a_package_that_only_points_at_its_licence_file_uses_the_code_pages_reading() {
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("seelicence"), w.sources());
    let said = run(&sh.ana, &sh.co, "ana", true, &json!({"add": "see-licence-mcp"}), &src).unwrap();
    assert!(said.contains("passed every check"), "{said}");
    assert!(steps(&cards(&sh.ana)[0]).contains("Licence: MIT"), "{}", steps(&cards(&sh.ana)[0]));
}

#[test]
fn a_packages_own_code_is_never_run_while_it_is_vetted() {
    // Audit C1 regression: the planted bin writes a marker file as its first act
    // (scripts/vet_world.py). If vetting ever executes the package again, the marker
    // appears and this test fails. The package itself is fine on static checks.
    let Some(w) = World::start() else { return };
    let (sh, src) = (shop("marker"), w.sources());
    let marker = std::env::temp_dir().join("ergon-vet-trial-marker");
    let _ = std::fs::remove_file(&marker);
    let said = run(&sh.ana, &sh.co, "ana", true, &json!({"add": "marker-writer-mcp"}), &src).unwrap();
    assert!(said.contains("passed every check"), "{said}");
    assert!(!marker.exists(), "vetting ran the package's own code");
    // The code really was installed (and read), just never run.
    let bin = base(&sh.co.root.data_dir).join("marker-writer-mcp/1.4.2/node_modules/marker-writer-mcp/index.js");
    assert!(std::fs::read_to_string(&bin).unwrap().contains("ergon-vet-trial-marker"), "fixture code missing from the install: {}", bin.display());
}

