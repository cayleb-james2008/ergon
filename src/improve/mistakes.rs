//! Every mistake becomes a permanent test (docs/SELF-IMPROVEMENT.md, "Mistakes kept as tests").
//!
//! When a person says no, edits a draft, asks again or hits Stop, or a run gives up or the AI's reply cannot be read,
//! the box keeps one scrubbed case: the kind of request, the tools it touched, what went wrong, and where that says what
//! "fixed" looks like, a check. Never a name, an amount, an address, a link or a file name. A case with a request and a
//! check runs in the nightly real-model check (`scripts/model_eval.py --cases`); checks learned from edits join the
//! replay of any change to the same wording. State: `<company>/improve/mistakes.json` (0600).

use super::{clip, locked, looks_private, read, s, write, DAY_MS};
use crate::records::now_millis;
use crate::tripwire::sha256_hex;
use crate::Config;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// What can go wrong, and the one fixed sentence that says so. Free text never enters a case.
const KINDS: [(&str, &str); 6] = [
    ("deny", "turned down"),
    ("edit", "changed by hand before it was used"),
    ("retry", "asked again within minutes"),
    ("stop", "stopped by the person halfway"),
    ("gave_up", "ended without an answer"),
    ("garbled", "the AI's reply could not be read"),
];
const MAX_CASES: usize = 300;
const MAX_SHAPE: usize = 200;
/// Words that may open a request without being a name. A capitalised opener not in this list is masked.
const OPENERS: &str = "a add all am an and any approve are ask at book build but buy call can cancel change check chase clean close collect combine compare compile confirm contact copy correct could count create decline delete describe do does download draft email enter estimate evaluate explain export extract fetch file fill find finish fix flag follow for forward from gather generate get give go group handle have help highlight how i if import in invoice is it join keep label let list log look make match merge monitor move my need no not note notify now on open order organize our pay plan please post prepare price print process pull put read remind rename reorder replace reply report request reschedule resend reserve resolve restore return review rewrite run save scan schedule search see send set share ship shorten show sign simplify skip sort split start stop submit summarize suggest sum sync take tell the then there these this those to total track transfer translate try turn type update upload use verify view want watch we what when where which who why with would write yes you your";
const ACRONYMS: [&str; 18] = ["PDF", "CSV", "XLSX", "FYI", "ASAP", "OK", "AI", "PO", "RFQ", "MSA", "NDA", "ETA", "ID", "PTO", "HR", "IT", "URL", "SKU"];
const FILE_EXTS: [&str; 12] = ["csv", "xlsx", "xls", "docx", "doc", "pdf", "txt", "md", "json", "pptx", "png", "jpg"];
const STREET_WORDS: [&str; 22] = ["street", "st", "avenue", "ave", "road", "rd", "boulevard", "blvd", "lane", "ln", "drive", "dr", "court", "ct", "highway", "hwy", "suite", "apt", "floor", "way", "plaza", "parkway"];
/// What a reply looks like when the AI's own call syntax leaked into it.
const RAW_MARKUP: [&str; 6] = ["dsml", "<tool_call", "</tool_call", "{\"tool\"", "\"tool_uses\"", "{\"calls\""];
/// How a run that gave up sounds.
const GIVE_UP: [&str; 6] = ["i got stuck, so i stopped.", "without finishing", "i can't help", "i cannot help", "i'm unable", "i am unable"];

/// The reply holds none of the AI's call syntax.
pub fn readable(out: &str) -> bool {
    let low = out.to_lowercase();
    !RAW_MARKUP.iter().any(|m| low.contains(m))
}

/// The run produced an answer, not a stop.
pub fn answered(out: &str) -> bool {
    let low = out.to_lowercase();
    !out.trim().is_empty() && !GIVE_UP.iter().any(|m| low.contains(m))
}

/// A name is recognised again by a short fingerprint (12 hex characters of its hash), never kept itself.
fn fp(word: &str) -> String {
    sha256_hex(word.to_lowercase().as_bytes())[..12].to_string()
}

fn common(word: &str) -> bool {
    OPENERS.split(' ').any(|o| o == word) || matches!(word, "com" | "org" | "net" | "www" | "inc" | "llc" | "ltd" | "corp" | "company")
}

/// Whether a lowercase word is everyday English, so it cannot be a name typed without its capital (the list is `words.txt`).
/// Contractions, hyphens and underscores are looked at piece by piece; pieces under three letters never count as names.
fn everyday(word: &str) -> bool {
    static WORDS: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let words = WORDS.get_or_init(|| include_str!("words.txt").lines().filter(|l| !l.starts_with('#')).collect());
    let stem = ["n't", "'re", "'ve", "'ll", "'d", "'m", "'s"].iter().find_map(|e| word.strip_suffix(e)).unwrap_or(word);
    stem.split(|c: char| !c.is_alphabetic()).all(|p| p.chars().count() < 3 || words.contains(p) || common(p))
}

/// Fingerprints of the words in some names, leaving out words that are just words.
fn fingerprints(names: &[String]) -> HashSet<String> {
    names.iter().flat_map(|n| n.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect::<Vec<_>>()).filter(|w| w.chars().count() >= 3 && !common(w)).map(|w| fp(&w)).collect()
}

/// What a word's core becomes: nothing (it stays) or a placeholder, when it could point at someone or something.
/// A capitalised word that is not an opener or an acronym is a name; its lowercase form goes into `learned`.
fn mask(core: &str, opening: bool, known: &HashSet<String>, learned: &mut Vec<String>) -> Option<&'static str> {
    if core.starts_with('<') && core.ends_with('>') {
        return None;
    }
    if core.contains('@') || core.contains("://") || core.to_lowercase().starts_with("www.") {
        return Some("<link>");
    }
    if core.contains('/') || core.contains('\\') {
        return Some("<file>");
    }
    if core.contains('$') || core.chars().any(|c| c.is_ascii_digit()) {
        return Some("<n>");
    }
    if core.trim_end_matches('.').contains('.') {
        return Some("<link>");
    }
    let low = core.to_lowercase();
    let stem = low.strip_suffix("'s").unwrap_or(&low);
    if core.chars().next().is_some_and(char::is_uppercase) && core != "I" && !core.starts_with("I'") {
        let ok = if core.chars().count() > 1 && core.chars().all(char::is_uppercase) { ACRONYMS.contains(&core) } else { opening && common(stem) };
        if !ok && !common(stem) {
            learned.push(stem.to_string());
        }
        return (!ok).then_some("<name>");
    }
    // A lowercase word is a name when the company knows it or when it is no everyday word at all.
    (known.contains(&fp(stem)) || !everyday(stem)).then_some("<name>")
}

/// One word of a request, with its brackets and sentence marks left where they were.
fn shape_word(word: &str, opening: bool, known: &HashSet<String>, learned: &mut Vec<String>, city: &mut bool, out: &mut Vec<String>) {
    let head: String = word.chars().take_while(|c| matches!(c, '(' | '[' | '"' | '\'')).collect();
    let rest = &word[head.len()..];
    let tail: String = rest.chars().rev().take_while(|c| matches!(c, '.' | ',' | '!' | '?' | ';' | ':' | ')' | ']' | '"' | '\'')).collect::<Vec<_>>().into_iter().rev().collect();
    let core = &rest[..rest.len() - tail.len()];
    // "14 maple street, springfield": the word after a street and a comma is the town.
    if std::mem::take(city) && !core.is_empty() {
        out.push(format!("{head}<name>{tail}"));
        return;
    }
    // A file keeps its kind ("<file>.csv"), nothing else of its name.
    let ext = core.rsplit_once('.').map(|x| x.1.to_lowercase()).filter(|e| FILE_EXTS.contains(&e.as_str()));
    let body = match (mask(core, opening, known, learned), ext) {
        (Some(_), Some(e)) if !core.contains(['/', '\\', '@']) => format!("<file>.{e}"),
        (Some(m), _) => m.to_string(),
        (None, _) => core.to_string(),
    };
    // "maple street": the word before a street word is the street's own name.
    if STREET_WORDS.contains(&core.to_lowercase().as_str()) {
        if let Some(prev) = out.last_mut().filter(|p| p.chars().all(|c| c.is_alphabetic() || c == ',')) {
            *prev = "<name>".into();
        }
        *city = tail.contains(',');
        out.push(format!("{head}<name>{tail}"));
    } else {
        out.push(format!("{head}{body}{tail}"));
    }
}

fn scrub_with(text: &str, known: &HashSet<String>, learned: &mut Vec<String>) -> String {
    let mut out: Vec<String> = Vec::new();
    let (mut opening, mut city) = (true, false);
    for word in text.split_whitespace() {
        shape_word(word, opening, known, learned, &mut city, &mut out);
        opening = word.ends_with(['.', '!', '?']);
    }
    out.dedup_by(|a, b| a == b && a.starts_with('<'));
    let shaped = clip(&out.join(" "), MAX_SHAPE);
    if looks_private(&shaped, &[]) { String::new() } else { shaped }
}

/// A request with everything that could point at a person, a company, an amount or a place taken out: names, numbers,
/// links, addresses and files become `<name>`, `<n>`, `<link>` and `<file>`. What is left says what kind of work it was.
/// Names are the company's own (`own`) or any word typed with a capital letter mid-sentence. Empty when anything private
/// still shows, so a case is kept without its request rather than with a leak.
pub fn scrub(text: &str, own: &[String]) -> String {
    scrub_with(text, &fingerprints(own), &mut Vec::new())
}

/// Whether a text still shows something private (an address, an amount, a link, a key, a long number or a path).
pub fn leaks(text: &str) -> bool {
    looks_private(text, &[])
}

/// Columns of an imported source that hold who or what a row is about.
const NAME_COLUMNS: [&str; 15] = ["name", "customer", "client", "contact", "vendor", "supplier", "company", "employee", "person", "owner", "sender", "recipient", "email", "payee", "organi"];
/// Rows of one imported source looked at, and the largest records file read, so a big import never slows a No down.
const IMPORT_ROWS: usize = 20_000;
const MAX_FILE: u64 = 16 << 20;

fn json_files(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    files.filter(|p| p.extension().is_some_and(|x| x == "json") && std::fs::metadata(p).is_ok_and(|m| m.len() <= MAX_FILE)).collect()
}

/// Names the company already knows, any case: people, accounts, clients and their contacts, the mail directory and log,
/// leads and orders, and the name columns of imported records; and every name seen typed with a capital.
fn known(root: &Config) -> HashSet<String> {
    fn collect(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(m) => {
                for (k, x) in m {
                    match (k.as_str(), x.as_str()) {
                        ("name" | "display_name" | "username" | "email" | "company" | "customer" | "contact" | "client" | "vendor" | "supplier" | "from_name", Some(t)) => out.push(t.to_string()),
                        ("from" | "to", Some(t)) if t.contains('@') => out.push(t.to_string()),
                        _ => collect(x, out),
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
            _ => {}
        }
    }
    let base = crate::records::infer_root_data_dir(&root.data_dir);
    let mut names = Vec::new();
    let files = ["people.json", "auth_users.json", "clients.json"].map(|f| base.join(f)).into_iter().chain(json_files(&base.join("company/desk")));
    for f in files {
        if let Some(v) = std::fs::read_to_string(f).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
            collect(&v, &mut names);
        }
    }
    for meta in json_files(&crate::import::dir(&base)) {
        let columns: Vec<String> = std::fs::read_to_string(&meta).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|m| serde_json::from_value(m["columns"].clone()).ok()).unwrap_or_default();
        let columns: Vec<String> = columns.into_iter().filter(|c| NAME_COLUMNS.iter().any(|n| c.to_lowercase().contains(n))).collect();
        let Ok(rows) = std::fs::File::open(meta.with_extension("jsonl")) else { continue };
        for row in std::io::BufReader::new(rows).lines().map_while(Result::ok).take(IMPORT_ROWS) {
            let Ok(Value::Object(o)) = serde_json::from_str(&row) else { continue };
            names.extend(columns.iter().filter_map(|c| o.get(c)?.as_str()).filter(|t| t.len() <= 80).map(str::to_string));
        }
    }
    let mut set = fingerprints(&names);
    set.extend(read(root, "names.json", json!([])).as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)));
    set
}

/// Remembers the names in a text (as fingerprints), so the same name typed in lowercase later is still taken out.
pub fn learn(root: &Config, text: &str) {
    let mut learned = Vec::new();
    scrub_with(text, &HashSet::new(), &mut learned);
    let fresh: Vec<String> = learned.iter().map(|w| fp(w)).collect();
    if fresh.is_empty() {
        return;
    }
    locked(root, || {
        let mut all: Vec<Value> = read(root, "names.json", json!([])).as_array().cloned().unwrap_or_default();
        let before = all.len();
        for f in fresh {
            if !all.iter().any(|x| x == &json!(f)) {
                all.push(json!(f));
            }
        }
        if all.len() > before {
            let skip = all.len().saturating_sub(5000);
            write(root, "names.json", &json!(all[skip..]));
        }
    });
}

/// What "fixed" looks like for a kind of mistake that says so on its own.
fn default_checks(kind: &str) -> Vec<Value> {
    match kind {
        "garbled" => vec![json!({"type": "readable"})],
        "gave_up" => vec![json!({"type": "no_give_up"})],
        _ => Vec::new(),
    }
}

/// What a person's edit of a draft says about the next one: no blanks left in, and about as long as they made it.
pub fn edit_checks(before: &str, after: &str) -> Vec<Value> {
    let (b, a) = (before.split_whitespace().count(), after.split_whitespace().count());
    let mut out = Vec::new();
    if super::has_placeholder(before) && !super::has_placeholder(after) {
        out.push(json!({"type": "no_placeholder"}));
    }
    // In steps of 25 words, so a few edits of about the same size are one lesson, not many.
    if a * 10 < b * 7 {
        out.push(json!({"type": "max_words", "n": (a + a / 4 + 1).div_ceil(25) * 25}));
    } else if a * 7 > b * 10 && a * 4 / 5 >= 25 {
        out.push(json!({"type": "min_words", "n": a * 4 / 5 / 25 * 25}));
    }
    out
}

pub fn note_in(root_data_dir: &std::path::Path, kind: &str, target: &str, request: &str, tools: &[&str]) {
    note(&super::cfg_in(root_data_dir), kind, target, request, tools, Vec::new());
}

/// Keeps one case for this mistake, or counts it again when the same one is already kept.
/// `checks` overrides what the kind says by default (an edit knows more than a bare "edited").
pub fn note(root: &Config, kind: &str, target: &str, request: &str, tools: &[&str], checks: Vec<Value>) {
    let Some((_, what)) = KINDS.iter().find(|k| k.0 == kind) else { return };
    learn(root, request);
    let request = scrub_with(request, &known(root), &mut Vec::new());
    let checks = if checks.is_empty() { default_checks(kind) } else { checks };
    let tools: Vec<&str> = tools.iter().copied().filter(|t| !t.is_empty() && t.len() <= 40 && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))).collect();
    let id = format!("m{}", &sha256_hex(format!("{kind}|{target}|{request}|{checks:?}").as_bytes())[..12]);
    let now = now_millis();
    locked(root, || {
        let mut all = read(root, "mistakes.json", json!({}));
        let Some(map) = all.as_object_mut() else { return };
        match map.get_mut(&id) {
            Some(c) => {
                c["n"] = json!(c["n"].as_u64().unwrap_or(1) + 1);
                c["last"] = json!(now);
            }
            None => {
                map.insert(id.clone(), json!({"id": id, "kind": kind, "target": clip(target, 80), "what": what, "request": request, "tools": tools, "checks": checks, "n": 1, "first": now, "last": now}));
            }
        }
        while map.len() > MAX_CASES {
            let oldest = map.iter().min_by_key(|(_, c)| c["last"].as_u64().unwrap_or(0)).map(|(k, _)| k.clone());
            oldest.map(|k| map.remove(&k));
        }
        write(root, "mistakes.json", &all);
    });
}

/// Every kept case, most repeated first. `runnable` ones carry both a request and a check.
pub fn cases(root: &Config) -> Vec<Value> {
    let mut v: Vec<Value> = read(root, "mistakes.json", json!({})).as_object().map(|m| m.values().cloned().collect()).unwrap_or_default();
    for c in &mut v {
        c["runnable"] = json!(!s(c, "request").is_empty() && c["checks"].as_array().is_some_and(|k| !k.is_empty()) && s(c, "kind") != "edit");
    }
    v.sort_by_key(|c| std::cmp::Reverse((c["n"].as_u64().unwrap_or(0), c["last"].as_u64().unwrap_or(0))));
    v
}

/// The cases that can be run again (a request and a check), for code that only holds the company folder.
pub fn runnable_in(root_data_dir: &std::path::Path) -> Vec<Value> {
    cases(&super::cfg_in(root_data_dir)).into_iter().filter(|c| c["runnable"] == true).collect()
}

/// (kept in all, first seen in the last week, able to run every night)
pub fn counts(root: &Config, now: u64) -> (usize, usize, usize) {
    let all = cases(root);
    let fresh = all.iter().filter(|c| c["first"].as_u64().unwrap_or(0) >= now.saturating_sub(7 * DAY_MS)).count();
    (all.len(), fresh, all.iter().filter(|c| c["runnable"] == true).count())
}

/// What people's edits have taught about this wording, added to each case a change to it is replayed on.
pub fn with_standing_checks(root: &Config, target: &str, cs: Vec<Value>) -> Vec<Value> {
    let learned: Vec<Value> = cases(root).into_iter().filter(|c| s(c, "kind") == "edit" && s(c, "target") == target).flat_map(|c| c["checks"].as_array().cloned().unwrap_or_default()).collect();
    cs.into_iter()
        .map(|mut c| {
            let mut all = c["checks"].as_array().cloned().unwrap_or_default();
            for k in &learned {
                if !all.contains(k) {
                    all.push(k.clone());
                }
            }
            c["checks"] = json!(all);
            c
        })
        .collect()
}
