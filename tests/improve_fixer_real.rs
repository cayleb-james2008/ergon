//! The library fixer's own instructions improved by the loop, with the real model. The proof run is ignored by default (it sends
//! demo scripts to the model provider, about two hundred calls): run it on purpose with
//!   ERGON_PROOF_PART=fixer ERGON_REAL_MODEL_KEY_FILE=<path> cargo test --test improve_fixer_real -- --ignored --nocapture
//! and `.proof/plan.json` listing "fixer" under "parts" (the same plan file the writer's proof reads). Demo data only.
//!
//! Fourteen made-up tools, each broken in one ordinary way, are the practice cases: the fixer is given the script and a sample and
//! must write a script that runs on the sample and prints what the tool is described to print. Every case is checked, without
//! the model, to fail as given and to pass with the reference fix, so a failure is the fixer's and not the case's.

use ergon_rs::self_improve::{self, ReplayCase, ReplayCheck, DEFAULT_IMPROVER_ID, DEFAULT_IMPROVER_INSTRUCTIONS};
use ergon_rs::{Config, DEFAULT_MODEL_BASE_URL, DEFAULT_MODEL_ID};
use serde_json::{json, Value};
use std::collections::BTreeMap;

struct Tool {
    name: &'static str,
    about: &'static str,
    params: &'static [&'static str],
    broken: &'static str,
    reference: &'static str,
    file: (&'static str, &'static str),
    args: &'static [&'static str],
    says: &'static str,
    never: &'static str,
}

const SALES: &str = "customer,amount\nAcme,100\nBeta,250\nCora,75\n";

fn tools() -> Vec<Tool> {
    vec![
        Tool { name: "count_rows", about: "Counts the data rows of a table (not the header), printing `rows: N`", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    `rows: ${rows.len()}`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    `rows: ${rows.len() - 1}`\n}",
            file: ("sales.csv", SALES), args: &["sales.csv"], says: "rows: 3", never: "rows: 4" },
        Tool { name: "total_amount", about: "Adds up the amount column of a table, printing `total: N`", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    for r in rows {\n        total = total + r[1].parse::<i64>().unwrap();\n    }\n    `total: ${total}`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    let i = 1;\n    while i < rows.len() {\n        total = total + rows[i][1].parse::<i64>().unwrap_or(0);\n        i = i + 1;\n    }\n    `total: ${total}`\n}",
            file: ("sales.csv", SALES), args: &["sales.csv"], says: "total: 425", never: "error" },
        Tool { name: "first_line", about: "Prints the first line of a file", params: &["path"],
            broken: "pub fn main(path) {\n    let text = host_read_file(path);\n    text.split(\"\\n\").collect::<Vec>()[0]\n}",
            reference: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    text.split(\"\\n\").collect::<Vec>()[0]\n}",
            file: ("notes.txt", "Order 17 shipped\nsecond line\n"), args: &["notes.txt"], says: "Order 17 shipped", never: "second line" },
        Tool { name: "big_orders", about: "Lists the customers whose amount is over 100, in the table's order, joined with `, `", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let names = [];\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][1] > \"100\" {\n            names.push(rows[i][0]);\n        }\n        i = i + 1;\n    }\n    let out = String::new();\n    for n in names {\n        if out.len() > 0 {\n            out.push_str(\", \");\n        }\n        out.push_str(n);\n    }\n    out\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let names = [];\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][1].parse::<i64>().unwrap_or(0) > 100 {\n            names.push(rows[i][0]);\n        }\n        i = i + 1;\n    }\n    let out = String::new();\n    for n in names {\n        if out.len() > 0 {\n            out.push_str(\", \");\n        }\n        out.push_str(n);\n    }\n    out\n}",
            file: ("orders.csv", "customer,amount\nAcme,20\nBeta,150\nCora,99\nDune,1000\n"), args: &["orders.csv"], says: "Beta, Dune", never: "Acme" },
        Tool { name: "count_customer", about: "Counts the rows of a table for one customer (spaces around names do not matter), printing `NAME: N`", params: &["path", "name"],
            broken: "pub fn main(path, name) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let n = 0;\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][0] == name {\n            n = n + 1;\n        }\n        i = i + 1;\n    }\n    `${name}: ${n}`\n}",
            reference: "pub fn main(path, name) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let n = 0;\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][0].trim() == name.trim() {\n            n = n + 1;\n        }\n        i = i + 1;\n    }\n    `${name}: ${n}`\n}",
            file: ("sales.csv", "customer,amount\nAcme ,10\nAcme,20\nBeta,5\n"), args: &["sales.csv", "Acme"], says: "Acme: 2", never: "Acme: 1" },
        Tool { name: "line_count", about: "Counts the lines of a file, printing `lines: N`; says `could not read FILE` when the file is missing", params: &["path"],
            broken: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    `lines: ${text.split(\"\\n\").collect::<Vec>().len()}`\n}",
            reference: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    if text.starts_with(\"error:\") {\n        return \"could not read \" + path;\n    }\n    `lines: ${text.split(\"\\n\").collect::<Vec>().len()}`\n}",
            file: ("other.txt", "x\n"), args: &["missing.txt"], says: "could not read missing.txt", never: "lines:" },
        Tool { name: "average_amount", about: "Averages the amount column (whole number, header excluded), printing `average: N`", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    let i = 1;\n    while i < rows.len() {\n        total = total + rows[i][0].parse::<i64>().unwrap_or(0);\n        i = i + 1;\n    }\n    `average: ${total / rows.len()}`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    let i = 1;\n    while i < rows.len() {\n        total = total + rows[i][0].parse::<i64>().unwrap_or(0);\n        i = i + 1;\n    }\n    `average: ${total / (rows.len() - 1)}`\n}",
            file: ("amounts.csv", "amount\n10\n20\n30\n"), args: &["amounts.csv"], says: "average: 20", never: "average: 15" },
        Tool { name: "shout_first_line", about: "Prints the first line of a file in capital letters", params: &["path"],
            broken: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    text.split(\"\\n\").collect::<Vec>()[0].upper()\n}",
            reference: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    text.split(\"\\n\").collect::<Vec>()[0].to_uppercase()\n}",
            file: ("note.txt", "hello team\nbye\n"), args: &["note.txt"], says: "HELLO TEAM", never: "error" },
        Tool { name: "list_names", about: "Lists the customer names of a table joined with ` and `", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let names = [];\n    let i = 1;\n    while i < rows.len() {\n        names.push(rows[i][0]);\n        i = i + 1;\n    }\n    let out = String::new();\n    for n in names {\n        if out.len() > 0 {\n            out.push_str(\", \");\n        }\n        out.push_str(n);\n    }\n    out\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let names = [];\n    let i = 1;\n    while i < rows.len() {\n        names.push(rows[i][0]);\n        i = i + 1;\n    }\n    let out = String::new();\n    for n in names {\n        if out.len() > 0 {\n            out.push_str(\" and \");\n        }\n        out.push_str(n);\n    }\n    out\n}",
            file: ("sales.csv", SALES), args: &["sales.csv"], says: "Acme and Beta and Cora", never: "Acme, Beta" },
        Tool { name: "dollar_total", about: "Adds up an amount column written like `$100`, printing `total: N`", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    let i = 1;\n    while i < rows.len() {\n        total = total + rows[i][0].parse::<i64>().unwrap_or(0);\n        i = i + 1;\n    }\n    `total: ${total}`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let total = 0;\n    let i = 1;\n    while i < rows.len() {\n        total = total + rows[i][0].replace(\"$\", \"\").parse::<i64>().unwrap_or(0);\n        i = i + 1;\n    }\n    `total: ${total}`\n}",
            file: ("prices.csv", "amount\n$100\n$250\n"), args: &["prices.csv"], says: "total: 350", never: "total: 0" },
        Tool { name: "year_of", about: "Prints the year of a date written like 2026-11-03", params: &["date"],
            broken: "pub fn main(date) {\n    date.split(\"-\").collect::<Vec>()[1]\n}",
            reference: "pub fn main(date) {\n    date.split(\"-\").collect::<Vec>()[0]\n}",
            file: ("unused.txt", "-"), args: &["2026-11-03"], says: "2026", never: "11" },
        Tool { name: "paid_share", about: "Prints the share of rows whose status is paid, as a whole-number percent like `75%` (header excluded)", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let paid = 0;\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][1] == \"paid\" {\n            paid = paid + 1;\n        }\n        i = i + 1;\n    }\n    `${paid * 100 / rows.len()}%`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let paid = 0;\n    let i = 1;\n    while i < rows.len() {\n        if rows[i][1] == \"paid\" {\n            paid = paid + 1;\n        }\n        i = i + 1;\n    }\n    `${paid * 100 / (rows.len() - 1)}%`\n}",
            file: ("status.csv", "id,status\n1,paid\n2,open\n3,paid\n4,paid\n"), args: &["status.csv"], says: "75%", never: "60%" },
        Tool { name: "reverse_words", about: "Prints the words of a file's first line in reverse order, separated by single spaces", params: &["path"],
            broken: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    let first = text.split(\"\\n\").collect::<Vec>()[0];\n    let words = first.split(\" \").collect::<Vec>();\n    let out = String::new();\n    let i = 0;\n    while i < words.len() {\n        if i > 0 {\n            out.push_str(\" \");\n        }\n        out.push_str(words[i]);\n        i = i + 1;\n    }\n    out\n}",
            reference: "pub fn main(path) {\n    let text = host_workspace_read(path);\n    let first = text.split(\"\\n\").collect::<Vec>()[0];\n    let words = first.split(\" \").collect::<Vec>();\n    let out = String::new();\n    let i = words.len();\n    while i > 0 {\n        i = i - 1;\n        if out.len() > 0 {\n            out.push_str(\" \");\n        }\n        out.push_str(words[i]);\n    }\n    out\n}",
            file: ("words.txt", "red green blue\nother\n"), args: &["words.txt"], says: "blue green red", never: "red green blue" },
        Tool { name: "largest_amount", about: "Prints the largest amount of a table's amount column, as `max: N`", params: &["path"],
            broken: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let best = 0;\n    let i = 1;\n    while i < rows.len() {\n        let v = rows[i][0].parse::<i64>().unwrap_or(0);\n        if v < best {\n            best = v;\n        }\n        i = i + 1;\n    }\n    `max: ${best}`\n}",
            reference: "pub fn main(path) {\n    let rows = host_parse_csv(host_workspace_read(path));\n    let best = 0;\n    let i = 1;\n    while i < rows.len() {\n        let v = rows[i][0].parse::<i64>().unwrap_or(0);\n        if v > best {\n            best = v;\n        }\n        i = i + 1;\n    }\n    `max: ${best}`\n}",
            file: ("amounts.csv", "amount\n120\n95\n300\n40\n"), args: &["amounts.csv"], says: "max: 300", never: "max: 0" },
    ]
}

/// The tool as the fixer is asked about it, the way `add_failure_case` records a failing tool.
fn practice_case(t: &Tool) -> ReplayCase {
    ReplayCase {
        case_id: format!("improver-{}", t.name),
        artifact_id: DEFAULT_IMPROVER_ID.into(),
        artifact_kind: "improver".into(),
        setup_files: BTreeMap::from([(t.file.0.to_string(), t.file.1.to_string())]),
        args: t.args.iter().map(|a| a.to_string()).collect(),
        prompt_or_input: format!("Fix this tool ({}) so it runs on the sample without an error. Its parameters are: {}.\n\n{}", t.about, t.params.join(", "), t.broken),
        checks: vec![ReplayCheck::ExpectOk, ReplayCheck::OutputContains(t.says.into()), ReplayCheck::OutputNotContains(t.never.into())],
    }
}

fn config(url: &str, key: Option<String>, tag: &str) -> Config {
    let root = std::env::temp_dir().join(format!("ergon-real-fixer-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let c = Config { data_dir: root.join("data"), workspace_dir: root.join("w"), memory_path: root.join("data/memory.md"), model_base_url: url.into(), model_id: DEFAULT_MODEL_ID.into(), api_key: key };
    c.ensure_dirs().unwrap();
    c
}

/// Runs a script on a tool's sample the way the library does, and says whether the case's checks pass.
fn passes(c: &Config, t: &Tool, source: &str) -> (bool, String) {
    std::fs::write(c.workspace_dir.join(t.file.0), t.file.1).unwrap();
    let args: Vec<String> = t.args.iter().map(|a| a.to_string()).collect();
    let (ok, out) = match ergon_rs::skills::run_library_skill(c, source, &args) { Ok(o) => (true, o), Err(e) => (false, e) };
    (ok && out.contains(t.says) && !out.contains(t.never), out)
}

#[test]
fn every_practice_case_fails_as_given_and_passes_with_its_reference_fix() {
    let c = config("http://127.0.0.1:9/v1", None, "fair");
    for t in tools() {
        let (given, out) = passes(&c, &t, t.broken);
        assert!(!given, "{} should fail as given but printed {out:?}", t.name);
        let (fixed, out) = passes(&c, &t, t.reference);
        assert!(fixed, "{} should pass with its reference fix but printed {out:?}", t.name);
    }
}

fn pct(x: f64) -> String { format!("{:.1}%", x * 100.0) }

#[test]
#[ignore]
fn the_fixer_improves_itself_with_the_real_model() {
    let plan: Value = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(".proof/plan.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
    let wanted = plan["parts"].as_array().is_some_and(|p| p.iter().any(|x| x == "fixer")) && std::env::var("ERGON_PROOF_PART").as_deref() == Ok("fixer");
    if !wanted {
        eprintln!("[proof] the fixer part is not in the plan, nothing to do");
        return;
    }
    let key = std::fs::read_to_string(std::env::var("ERGON_REAL_MODEL_KEY_FILE").expect("set ERGON_REAL_MODEL_KEY_FILE")).unwrap().trim().to_string();
    let c = config(&std::env::var("ERGON_REAL_MODEL_URL").unwrap_or_else(|_| DEFAULT_MODEL_BASE_URL.into()), Some(key), "real");
    let started = std::time::Instant::now();
    for t in tools() {
        self_improve::add_replay_case(&c.data_dir, practice_case(&t)).unwrap();
    }
    let say = |what: &str| eprintln!("[proof] {what} ({} min so far)", started.elapsed().as_secs() / 60);
    let mut log = format!("# The library fixer improving its own instructions, with the real model\n\nModel: {DEFAULT_MODEL_ID} through OpenCode Go. Demo data only: fourteen made-up tools, each broken in one ordinary way, with a sample and what a fixed run must print. Built-in instructions: \"{DEFAULT_IMPROVER_INSTRUCTIONS}\"\n\n");

    // 1. Chance alone: the built-in instructions against themselves on the held-back cases. Also shows how many the fixer fixes at all.
    say("the built-in instructions against themselves");
    let null = self_improve::compare_fixer_instructions(&c.data_dir, &c, DEFAULT_IMPROVER_INSTRUCTIONS, DEFAULT_IMPROVER_INSTRUCTIONS);
    log += &format!("## 1. The built-in fixer against itself (chance alone)\n\n{} held-back cases, each tried {} times by each side. Fixed on {} of tries (side one) and {} (side two). Average lift {:+.1} points, noise {:.1} points, clear: {}.\n\n", null["cases"], null["runs"], pct(null["before"].as_f64().unwrap_or(0.0)), pct(null["after"].as_f64().unwrap_or(0.0)), null["lift"].as_f64().unwrap_or(0.0) * 100.0, null["noise"].as_f64().unwrap_or(0.0) * 100.0, null["clear"]);

    // 2. The loop writes better instructions from the cases it may see and tests them on the rest, with the product's own gate.
    say("the loop looks at the fixer");
    let out = self_improve::propose_improvement_with_model(&c, &c.data_dir, None, DEFAULT_IMPROVER_ID);
    let mut results = json!({"model": DEFAULT_MODEL_ID, "null": null});
    match out {
        Err(e) => log += &format!("## 2. The loop did not try\n\n{e}\n\n"),
        Ok(o) => {
            let history = self_improve::artifact_history(&c.data_dir, DEFAULT_IMPROVER_ID);
            let candidate = history["versions"].as_array().unwrap().last().unwrap()["content"].as_str().unwrap().to_string();
            log += &format!("## 2. Better fixer instructions\n\nWritten by the real model from the practice cases it may see, with what the built-in instructions wrote on them:\n\n> {}\n\nThe loop's own test on the held-back cases: fixed on {} of tries before and {} after; **{}** ({}).\n\n", candidate.replace('\n', "\n> "), pct(o.champion_score), pct(o.candidate_score), if o.promoted { "adopted" } else { "not adopted" }, o.detail);
            results["candidate"] = json!(candidate);
            results["adopted"] = json!(o.promoted);
            results["loop_before"] = json!(o.champion_score);
            results["loop_after"] = json!(o.candidate_score);
            // 3. The same comparison again, twice, with fresh answers.
            let mut lifts = Vec::new();
            for k in 0..2 {
                say(&format!("repeat {} of 2", k + 1));
                let r = self_improve::compare_fixer_instructions(&c.data_dir, &c, DEFAULT_IMPROVER_INSTRUCTIONS, &candidate);
                log += &format!("- Repeat {}: fixed on {} before, {} after; average lift {:+.1} points, noise {:.1} points; clear: {}.\n", k + 1, pct(r["before"].as_f64().unwrap_or(0.0)), pct(r["after"].as_f64().unwrap_or(0.0)), r["lift"].as_f64().unwrap_or(0.0) * 100.0, r["noise"].as_f64().unwrap_or(0.0) * 100.0, r["clear"]);
                lifts.push(r);
            }
            results["repeats"] = json!(lifts);
            // 4. One step back.
            if o.promoted {
                self_improve::manual_rollback(&c.data_dir, None, DEFAULT_IMPROVER_ID).unwrap();
                let back = self_improve::artifact_history(&c.data_dir, DEFAULT_IMPROVER_ID);
                let active = back["versions"].as_array().unwrap().iter().find(|v| v["status"] == "active").unwrap()["content"].as_str().unwrap().to_string();
                assert_eq!(active, DEFAULT_IMPROVER_INSTRUCTIONS);
                log += "\n## 3. One step back\n\nUndone: the built-in instructions are in force again, exactly as before.\n";
            }
        }
    }
    println!("{log}\nRESULTS_JSON_START\n{}\nRESULTS_JSON_END", serde_json::to_string(&results).unwrap());
}
