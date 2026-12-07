//! Ergon updating Ergon: where an improvement goes, what the rules allow, and a release going
//! out ring by ring and coming back. Real git, real commands, the real updater over a local
//! feed; the "program" is a few lines of shell so a build takes no time.
#![cfg(unix)]

use ergon_rs::ship;
use ergon_rs::update::{asset_name, Config as UpdateConfig, Mode, Updater};
use ergon_rs::Config;
use serde_json::json;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

fn temp(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ship-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cfg(d: &Path) -> Config {
    Config { data_dir: d.join("data"), workspace_dir: d.join("data/workspace"), memory_path: d.join("data/memory.md"), model_base_url: String::new(), model_id: String::new(), api_key: None }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git").args(["-c", "user.name=t", "-c", "user.email=t@example.test"]).args(args).current_dir(dir).env("GIT_CEILING_DIRECTORIES", env!("CARGO_TARGET_TMPDIR")).output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// A repository shaped enough like Ergon: a version, and one line a person reads.
fn repo(d: &Path) -> (PathBuf, String) {
    let r = d.join("repo");
    std::fs::create_dir_all(r.join("src")).unwrap();
    std::fs::write(r.join("Cargo.toml"), "[package]\nname = \"ergon-rs\"\nversion = \"0.1.0\"\n").unwrap();
    std::fs::write(r.join("src/button.txt"), "Sumbit the quote\n").unwrap();
    git(&r, &["init", "-q", "-b", "main"]);
    git(&r, &["config", "user.name", "t"]);
    git(&r, &["config", "user.email", "t@example.test"]);
    git(&r, &["add", "-A"]);
    git(&r, &["commit", "-q", "-m", "start"]);
    let base = git(&r, &["rev-parse", "HEAD"]);
    (r, base)
}

const FIX: &str = "diff --git a/src/button.txt b/src/button.txt\n--- a/src/button.txt\n+++ b/src/button.txt\n@@ -1 +1 @@\n-Sumbit the quote\n+Submit the quote\n";

/// The operator's setup: build makes a program that prints its version and the button; each
/// ring records what it got, and is unhealthy while `sick-<ring>` exists.
fn setup(d: &Path, url: &str) -> Config {
    // A server setting that a build must never see.
    std::env::set_var("ERGON_TEST_SECRET", "hidden");
    let root = cfg(d);
    let (r, base) = repo(d);
    let seen = d.join("seen");
    std::fs::create_dir_all(&seen).unwrap();
    std::fs::create_dir_all(ship::dir(&root)).unwrap();
    let ring = |n: &str| json!({"name": n, "deploy": format!("echo $SHIP_VERSION > {}/{n}", seen.display()), "health": format!("test ! -e {}/sick-{n} || ! grep -q Submit {}/button", seen.display(), seen.display())});
    let build = format!(
        "cp src/button.txt {}/button; printf '#!/bin/sh\\necho ergon %s\\necho %s\\n' \"$SHIP_VERSION\" \"$(cat src/button.txt)\" > \"$SHIP_OUT/{}\"; chmod +x \"$SHIP_OUT/{}\"",
        seen.display(),
        asset_name("ergon"),
        asset_name("ergon")
    );
    let c = json!({"repo": r.to_string_lossy(), "base": base, "test": "grep -q quote src/button.txt && test -z \"$ERGON_TEST_SECRET\"", "build": build, "url": url, "release_repo": "o/r", "rings": [ring("box"), ring("canary"), ring("all")]});
    std::fs::write(ship::dir(&root).join("config.json"), c.to_string()).unwrap();
    root
}

fn filed(root: &Config, title: &str) -> String {
    let t = ship::intake(root, &json!({"area": "screen:quotes", "title": title, "why": "The button says \"Sumbit the quote\".", "suggestion": "Spell Submit right.", "times": 3})).unwrap();
    t["id"].as_str().unwrap().to_string()
}

fn status(root: &Config, id: &str) -> String {
    ship::get(root, id).unwrap()["status"].as_str().unwrap().to_string()
}

#[test]
fn what_is_ergons_travels_and_what_is_the_companys_stays() {
    // Recorded cases: (kind, what the agent said, where it goes).
    for (kind, said, goes) in [
        ("app_change", "ergon", "ergon"),
        ("app_change", "company", "company"),
        ("app_change", "", "company"),
        ("prompt", "ergon", "company"),
        ("skill", "ergon", "company"),
        ("subagent", "", "company"),
        ("setting", "ergon", "company"),
        ("connector", "ergon", "company"),
    ] {
        assert_eq!(ship::scope(kind, said), goes, "{kind} / {said}");
    }
    let own = vec!["Dana Reyes".to_string(), "Dana".to_string(), "Harbor Glass".to_string(), "You".to_string(), "admin".to_string(), "Art".to_string()];
    // The stand-in names of a new installation, and a name inside another word, are not leaks.
    assert!(ship::ticket("screen:start", "Your admin page starts slowly", "You wait.", "Start faster.", 1, &own).is_ok());
    let ok = ship::ticket("screen:quotes", "A button is misspelled", "It says \"Sumbit\".", "Spell it Submit.", 4, &own).unwrap();
    let mut keys: Vec<&String> = ok.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["area", "suggestion", "times", "title", "why"], "nothing else about the company travels");
    for private in ["Dana could not find it", "the harbor glass quote", "write to kim@example.com", "invoice 88213 failed", "C:\\Users\\kim\\file.xlsx"] {
        assert!(ship::ticket("screen:quotes", "A problem", private, "Fix it.", 1, &own).is_err(), "{private}");
    }
}

#[test]
fn the_rules_never_wave_through_anything_that_guards_ergon() {
    let risk = |f: &str| ship::risk(&[f.to_string()]);
    for f in ["src/auth.rs", "src/update.rs", "src/ship.rs", "src/improve.rs", "src/server/mod.rs", "src/backup.rs", "tests/e2e.rs", "deploy/box/install-box.sh", "Cargo.toml", "frontend/package.json", ".github/workflows/release.yml", "src/tripwire.rs", "src/service.rs", "src/main.rs"] {
        assert_eq!(risk(f), "guarded", "{f}");
    }
    assert_eq!(risk("docs/BOX-INSTALL.md"), "low");
    assert_eq!(risk("frontend/src/styles/app.css"), "low");
    assert_eq!(risk("frontend/src/views/Today.tsx"), "normal");
    assert_eq!(ship::risk(&["docs/a.md".into(), "src/auth.rs".into()]), "guarded", "one guarded file is enough");
    // A rename out of a guarded folder is still seen.
    assert_eq!(ship::risk(&ship::patch_facts("diff --git a/src/auth.rs b/docs/x.md\nrename from src/auth.rs\nrename to docs/x.md\n").0), "guarded");

    // Whatever the two sides are called, git applies the same file, and so do the rules.
    let odd = "diff --git i/src/server/mod.rs w/src/server/mod.rs\n--- i/src/server/mod.rs\n+++ w/src/server/mod.rs\n@@ -1 +1 @@\n-a\n+b\n";
    assert_eq!(ship::patch_facts(odd), (vec!["src/server/mod.rs".to_string()], 2));
    assert_eq!(ship::risk(&ship::patch_facts(odd).0), "guarded");

    let t = |risk: &str, lines: usize, passed: bool| json!({"status": "waiting", "risk": risk, "lines": lines, "result": {"passed": passed}});
    let all_auto = json!({"low": "auto", "normal": "auto", "guarded": "auto"});
    assert!(ship::automatic(&all_auto, &t("low", 2, true)));
    assert!(ship::automatic(&all_auto, &t("normal", 40, true)));
    assert!(!ship::automatic(&all_auto, &t("normal", 41, true)), "too large");
    assert!(!ship::automatic(&all_auto, &t("normal", 2, false)), "did not pass");
    assert!(!ship::automatic(&all_auto, &t("guarded", 1, true)), "guarded is never automatic");
    assert!(!ship::automatic(&json!({"low": "ask", "normal": "ask"}), &t("low", 1, true)));

    let d = temp("policy");
    let root = cfg(&d);
    assert_eq!(ship::policy(&root), json!({"low": "ask", "normal": "ask", "guarded": "ask"}), "nothing is automatic until the operator says so");
    assert!(ship::set_policy(&root, "guarded", "auto", "op").is_err());
    ship::set_policy(&root, "low", "auto", "op").unwrap();
    assert_eq!(ship::policy(&root)["low"], "auto");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_fix_waits_for_a_yes_goes_out_in_rings_and_can_be_taken_back() {
    let d = temp("rings");
    let root = setup(&d, "http://127.0.0.1:1");
    let seen = |n: &str| std::fs::read_to_string(d.join("seen").join(n)).unwrap_or_default().trim().to_string();
    let id = filed(&root, "A button is misspelled");
    assert_eq!(filed(&root, "a button is misspelled"), id, "the same complaint is one ticket");
    assert_eq!(ship::get(&root, &id).unwrap()["times"], 6);

    assert!(ship::roll_out(&root, &id).is_err(), "nothing goes out without a fix and a yes");
    ship::set_patch(&root, &id, FIX, "model").unwrap();
    let t = ship::build(&root, &id).unwrap();
    assert_eq!((t["status"].as_str().unwrap(), t["risk"].as_str().unwrap(), t["lines"].as_u64().unwrap()), ("waiting", "normal", 2), "{t}");
    assert_eq!(t["result"]["version"], "0.1.1");
    assert!(ship::roll_out(&root, &id).is_err(), "tested is not approved");
    assert_eq!(seen("box"), "", "nothing was released yet");

    ship::approve(&root, &id, "op", false).unwrap();
    assert_eq!(ship::roll_out(&root, &id).unwrap()["status"], "live");
    assert_eq!([seen("box"), seen("canary"), seen("all")], ["0.1.1", "0.1.1", "0.1.1"]);

    let t = ship::undo(&root, &id, "op", "changed my mind").unwrap();
    assert_eq!(t["status"], "undone", "{}", t["undo"]);
    assert_eq!([seen("box"), seen("all")], ["0.1.2", "0.1.2"], "undo is a newer release");
    assert_eq!(seen("button"), "Sumbit the quote", "made from the previous code exactly");
    assert!(ergon_rs::improve::verify_audit(&root));
    let events: Vec<String> = ergon_rs::improve::audit_entries(&root).iter().filter_map(|e| e["event"].as_str().map(str::to_string)).collect();
    for e in ["ship:received", "ship:written", "ship:tested", "ship:approved", "ship:ring-ok", "ship:live", "ship:undone"] {
        assert!(events.iter().any(|x| x == e), "{e} missing from {events:?}");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_ring_that_fails_its_check_stops_the_rollout_and_puts_the_old_code_back() {
    let d = temp("sick");
    let root = setup(&d, "http://127.0.0.1:1");
    let seen = |n: &str| std::fs::read_to_string(d.join("seen").join(n)).unwrap_or_default().trim().to_string();
    let id = filed(&root, "A button is misspelled");
    ship::set_patch(&root, &id, FIX, "model").unwrap();
    ship::build(&root, &id).unwrap();
    ship::approve(&root, &id, "op", false).unwrap();
    std::fs::write(d.join("seen/sick-canary"), "").unwrap();
    let t = ship::roll_out(&root, &id).unwrap();
    assert_eq!(t["status"], "undone", "{}", t["undo"]);
    assert_eq!(t["reached"], json!(["box", "canary"]));
    assert_eq!(seen("all"), "", "the rest never got it");
    assert_eq!([seen("box"), seen("canary")], ["0.1.2", "0.1.2"]);
    assert!(t["undo"]["reason"].as_str().unwrap().contains("canary"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_patch_that_breaks_the_tests_or_the_guards_goes_nowhere() {
    let d = temp("bad");
    let root = setup(&d, "http://127.0.0.1:1");
    let id = filed(&root, "A button is misspelled");
    ship::set_policy(&root, "normal", "auto", "op").unwrap();
    // Removes the word the test looks for.
    ship::set_patch(&root, &id, &FIX.replace("+Submit the quote", "+Submit it"), "model").unwrap();
    let t = ship::build(&root, &id).unwrap();
    assert_eq!(t["status"], "failed", "{t}");
    assert!(ship::approve(&root, &id, "op", true).is_err());

    // A guarded change is not covered by the rule and needs the second confirmation.
    let guarded = "diff --git a/src/auth_note.txt b/src/auth_note.txt\nnew file mode 100644\n--- /dev/null\n+++ b/src/auth_note.txt\n@@ -0,0 +1 @@\n+hello\n";
    ship::set_patch(&root, &id, guarded, "model").unwrap();
    let t = ship::build(&root, &id).unwrap();
    assert_eq!((t["status"].as_str().unwrap(), t["risk"].as_str().unwrap()), ("waiting", "guarded"), "{t}");
    assert!(ship::approve(&root, &id, "op", false).is_err());
    assert_eq!(ship::approve(&root, &id, "op", true).unwrap()["status"], "approved");

    // What goes out must be what was tested.
    let v = ship::get(&root, &id).unwrap()["result"]["version"].as_str().unwrap().to_string();
    std::fs::write(ship::dir(&root).join("feed/files").join(v).join(asset_name("ergon")), "swapped").unwrap();
    assert!(ship::roll_out(&root, &id).unwrap_err().contains("changed after it was tested"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_rule_the_operator_set_sends_a_small_passing_fix_on_without_asking() {
    let d = temp("auto");
    let root = setup(&d, "http://127.0.0.1:1");
    let id = filed(&root, "A button is misspelled");
    ship::set_policy(&root, "normal", "auto", "op").unwrap();
    ship::set_patch(&root, &id, FIX, "model").unwrap();
    let t = ship::build(&root, &id).unwrap();
    assert_eq!((t["status"].as_str().unwrap(), t["approved_by"].as_str().unwrap()), ("approved", "rule"), "{t}");
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn the_model_writes_the_edit_from_the_ticket_and_the_lines_that_match() {
    let d = temp("draft");
    let root = setup(&d, "http://127.0.0.1:1");
    let id = filed(&root, "A button is misspelled");
    let ask = |_: &str, user: &str| {
        assert!(user.contains("src/button.txt:1:Sumbit the quote"), "{user}");
        Ok("Sure: {\"file\": \"src/button.txt\", \"find\": \"Sumbit\", \"replace\": \"Submit\"}".to_string())
    };
    let t = ship::draft(&root, &id, &ask).unwrap();
    assert_eq!(t["status"], "written");
    assert!(t["patch"].as_str().unwrap().contains("+Submit the quote"));
    let elsewhere = |_: &str, _: &str| Ok("{\"file\": \"../x\", \"find\": \"a\", \"replace\": \"b\"}".to_string());
    assert!(ship::draft(&root, &id, &elsewhere).is_err());
    assert_eq!(status(&root, &id), "written");
    std::fs::remove_dir_all(&d).unwrap();
}

/// Serves the feed folder the way any web host would.
fn serve(dir: PathBuf) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut c in l.incoming().flatten() {
            let mut buf = [0u8; 4096];
            let n = c.read(&mut buf).unwrap_or(0);
            let path = String::from_utf8_lossy(&buf[..n]).split_whitespace().nth(1).unwrap_or("/").to_string();
            let (code, body) = match std::fs::read(dir.join(path.trim_start_matches('/'))) {
                Ok(b) if !path.contains("..") => ("200 OK", b),
                _ => ("404 Not Found", Vec::new()),
            };
            let _ = c.write_all(format!("HTTP/1.1 {code}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).as_bytes());
            let _ = c.write_all(&body);
        }
    });
    url
}

#[test]
fn the_real_updater_installs_the_release_and_then_the_undo_only_with_the_right_signature() {
    let d = temp("updater");
    let url = {
        let feed = d.join("data/ship/feed");
        std::fs::create_dir_all(&feed).unwrap();
        serve(feed)
    };
    let root = setup(&d, &url);
    let exe = d.join("ergon");
    std::fs::write(&exe, "#!/bin/sh\necho ergon 0.1.0\n").unwrap();
    std::process::Command::new("chmod").args(["+x"]).arg(&exe).status().unwrap();
    let updater = |ring: &str, current: &'static str, key: Option<String>| {
        Updater::new(UpdateConfig { bin: "ergon", current, repo: "o/r".into(), api: format!("{url}/{ring}"), mode: Mode::Auto, exe: exe.clone(), allow_dev: true, may_apply: true, allow_unsigned: false, pubkey: key })
    };
    let id = filed(&root, "A button is misspelled");
    ship::set_patch(&root, &id, FIX, "model").unwrap();
    ship::build(&root, &id).unwrap();
    ship::approve(&root, &id, "op", false).unwrap();
    ship::roll_out(&root, &id).unwrap();
    let says = || String::from_utf8(Command::new(&exe).output().unwrap().stdout).unwrap();
    let key = ship::public_key(&root).unwrap();

    let wrong: String = key.chars().rev().collect();
    assert!(updater("canary", "0.1.0", Some(wrong)).apply().unwrap_err().contains("signature"));
    assert!(updater("canary", "0.1.0", None).apply().unwrap_err().contains("not signed"));
    assert!(says().contains("0.1.0"), "nothing was installed");

    assert_eq!(updater("canary", "0.1.0", Some(key.clone())).apply().unwrap(), "0.1.1");
    assert!(says().contains("Submit the quote"));

    ship::undo(&root, &id, "op", "test").unwrap();
    assert_eq!(updater("canary", "0.1.1", Some(key)).apply().unwrap(), "0.1.2");
    assert!(says().contains("Sumbit the quote"), "{}", says());
    std::fs::remove_dir_all(&d).unwrap();
}
